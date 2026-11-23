#!/usr/bin/env bash
# Creates the relmap GitHub App from manifest.json beside this script,
# for your account or an organization, and stores what relmap's
# workflows need to mint its tokens: the App's ID as the Actions
# variable RELMAP_APP_ID and its private key as the Actions secret
# RELMAP_APP_KEY. See README.md beside this file.
#
#   create.sh [--org ORG] [--repo OWNER/NAME]... [--name NAME]
#             [--port PORT | --listen HOST:PORT] [--callback-url URL]
#             [--key-dir DIR] [--no-open]
#
# GitHub's manifest flow takes one form submitted from a browser: this
# script serves that form on 127.0.0.1:8617 (or --listen), opens it, and
# waits for GitHub to send the browser back with a one-time code, which
# it trades for the App's ID and key (POST /app-manifests/CODE/conversions).
# On a headless host, forward the port (ssh -L) or give --callback-url,
# the public URL ending in /callback that reaches the listen address.
# Needs gh (signed in, with rights to set the organization's or the
# repositories' Actions variables and secrets), jq and python3.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
org=""
name=""
host=127.0.0.1
port=8617
callback_url=""
key_dir="${XDG_CONFIG_HOME:-$HOME/.config}/relmap/apps"
open_browser=1
timeout="${RELMAP_APP_CREATE_TIMEOUT:-600}"
repos=()

die() {
  echo "create.sh: $*" >&2
  exit 1
}

while [ $# -gt 0 ]; do
  case "$1" in
  --org) org="${2:?--org takes an organization}" && shift 2 ;;
  --repo) repos+=("${2:?--repo takes OWNER/NAME}") && shift 2 ;;
  --name) name="${2:?--name takes a name}" && shift 2 ;;
  --port) port="${2:?--port takes a port}" && shift 2 ;;
  --listen)
    listen="${2:?--listen takes HOST:PORT}"
    host="${listen%:*}" port="${listen##*:}"
    [ "$host" != "$listen" ] && [ -n "$host" ] || die "--listen takes HOST:PORT, not $listen"
    shift 2
    ;;
  --callback-url) callback_url="${2:?--callback-url takes a URL}" && shift 2 ;;
  --key-dir) key_dir="${2:?--key-dir takes a directory}" && shift 2 ;;
  --no-open) open_browser=0 && shift ;;
  -h | --help) sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//' && exit 0 ;;
  *) die "unknown argument: $1 (see --help)" ;;
  esac
done

case "$port" in
'' | *[!0-9]*) die "the port must be a number, not $port" ;;
esac
# GitHub sends the browser to this URL; the server answers only /callback.
case "$callback_url" in
'') ;;
http://*/callback | https://*/callback) ;;
*) die "--callback-url must end in /callback and be an http(s) URL, not $callback_url" ;;
esac

for tool in gh jq python3; do
  command -v "$tool" >/dev/null 2>&1 || die "$tool is not on PATH"
done

# An App's name is unique across GitHub, so the default carries the
# owner's: relmap-<org>, or relmap-<your login>.
if [ -z "$name" ]; then
  if [ -n "$org" ]; then
    name="relmap-$org"
  else
    login="$(gh api user --jq .login)" || die "gh cannot read your account: sign in with gh auth login"
    name="relmap-$login"
  fi
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
chmod 700 "$work"

state="$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')"
redirect="${callback_url:-http://$host:$port/callback}"
if [ -n "$org" ]; then
  action="https://github.com/organizations/$org/settings/apps/new?state=$state"
else
  action="https://github.com/settings/apps/new?state=$state"
fi
manifest="$(jq -c --arg name "$name" --arg redirect "$redirect" \
  '.name = $name | .redirect_url = $redirect' "$here/manifest.json")"

# The one page and the callback. It exits once GitHub has sent the
# browser back with this run's state, or after the timeout.
cat >"$work/serve.py" <<'PY'
import html, os, sys, threading, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

manifest, action, state = os.environ["MANIFEST"], os.environ["ACTION"], os.environ["STATE"]
out, host, port = os.environ["OUT"], os.environ["HOST"], int(os.environ["PORT"])
timeout = int(os.environ["TIMEOUT"])
page = (
    '<!doctype html><meta charset="utf-8"><title>Create the relmap App</title>'
    f'<form id="f" method="post" action="{html.escape(action)}">'
    f'<input type="hidden" name="manifest" value="{html.escape(manifest)}">'
    "<button>Create the GitHub App</button></form>"
    '<script>document.getElementById("f").submit()</script>'
)
done = threading.Event()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, body):
        data = body.encode()
        self.send_response(status)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        query = urllib.parse.parse_qs(url.query)
        if url.path == "/":
            self.reply(200, page)
        elif url.path == "/callback":
            code = query.get("code", [""])[0]
            if query.get("state", [""])[0] != state or not code:
                self.reply(400, "This is not the answer to this run's form; start again from the terminal.")
                return
            with open(out, "w") as f:
                f.write(code)
            self.reply(200, "The App is created. Return to the terminal to finish.")
            done.set()
        else:
            self.reply(404, "not found")


server = ThreadingHTTPServer((host, port), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
print(f"listening on http://{host}:{port}/", file=sys.stderr, flush=True)
ok = done.wait(timeout)
server.shutdown()
sys.exit(0 if ok else 2)
PY

page="http://$host:$port/"
echo "Open $page to create the GitHub App $name; it submits the App's manifest to GitHub, where you confirm it." >&2
if [ -n "$callback_url" ]; then
  echo "Through the callback URL's host, the page is ${callback_url%callback}" >&2
fi
if [ "$open_browser" = 1 ]; then
  if command -v open >/dev/null 2>&1; then
    (sleep 1 && open "$page") &
  elif command -v xdg-open >/dev/null 2>&1; then
    (sleep 1 && xdg-open "$page" >/dev/null 2>&1) &
  fi
fi
status=0
MANIFEST="$manifest" ACTION="$action" STATE="$state" OUT="$work/code" HOST="$host" PORT="$port" TIMEOUT="$timeout" \
  python3 -I "$work/serve.py" || status=$?
[ "$status" = 0 ] || die "GitHub did not send the browser back within ${timeout}s; nothing was created on this side (run again)"

code="$(cat "$work/code")"
gh api -X POST "app-manifests/$code/conversions" >"$work/app.json" ||
  die "GitHub would not trade the code for the App's credentials (codes expire within an hour and work once); if the App was created, generate a key in its settings and store it as described in README.md"
id="$(jq -r .id "$work/app.json")"
slug="$(jq -r .slug "$work/app.json")"
[ -n "$id" ] && [ "$id" != null ] && [ -n "$slug" ] && [ "$slug" != null ] ||
  die "GitHub's answer names no App"

# The key is kept, readable by you alone, for the repositories you add
# later; GitHub shows it only this once.
mkdir -p "$key_dir"
chmod 700 "$key_dir"
key="$key_dir/$slug.pem"
(
  umask 077
  jq -r .pem "$work/app.json" >"$key"
)
echo "created the App $slug (ID $id); its private key is in $key" >&2

stored=0
if [ -n "$org" ]; then
  gh variable set RELMAP_APP_ID --org "$org" --visibility all --body "$id"
  gh secret set RELMAP_APP_KEY --org "$org" --visibility all <"$key"
  echo "stored RELMAP_APP_ID and RELMAP_APP_KEY for every repository of $org" >&2
  stored=1
fi
for repo in ${repos[@]+"${repos[@]}"}; do
  gh variable set RELMAP_APP_ID --repo "$repo" --body "$id"
  gh secret set RELMAP_APP_KEY --repo "$repo" <"$key"
  echo "stored RELMAP_APP_ID and RELMAP_APP_KEY in $repo" >&2
  stored=1
done
if [ "$stored" = 0 ]; then
  cat >&2 <<EOF
To let a repository's workflows use the App, store its ID and key there:
  gh variable set RELMAP_APP_ID --repo OWNER/NAME --body $id
  gh secret set RELMAP_APP_KEY --repo OWNER/NAME < $key
EOF
fi
echo "Install it on the repositories relmap should work in: https://github.com/apps/$slug/installations/new" >&2
echo "$slug"
