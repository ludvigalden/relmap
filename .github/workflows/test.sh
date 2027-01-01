#!/usr/bin/env bash
# Holds the workflows beside this script to one rule: a job that runs a
# repository's own code (its actions, builds, tests and dependencies)
# names no secret that can write or publish, and its workflow token
# writes nothing. Every job counts as one, a new job too, unless it is
# listed below as publishing; a listed job runs none of that code. Then it breaks a copy
# of the workflows in each of those ways and checks each is caught.
# Needs jq and yq, ruby, or python3 with PyYAML; talks to nothing.
# `relmap check` runs it (relmap.workflow-secrets), and the gate's job
# `actions`.
#
#   .github/workflows/test.sh
#
# Prints one line per case and exits nonzero when one fails.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# The secrets any job may name: each reads, and nothing else. What
# GITHUB_TOKEN may do is the job's permissions, which are held too.
reading='["RELMAP_READ_TOKEN", "RELMAP_DEPENDENCY_TOKEN", "GITHUB_TOKEN"]'
# The jobs that write, publish or hold a signing key, per workflow file.
# They take what the other jobs built as files, and run relmap's own
# scripts alone.
writing='{
  "relmap.yml": ["sign", "publish", "npm", "oci", "store", "homebrew", "verify", "cleanup"],
  "main-build.yml": ["publish"],
  "release.yml": ["publish", "verify", "cleanup"],
  "ci.yml": ["finish"]
}'
# Those of them that check the repository out, to read a file of it: the
# formula's template, and in relmap's own release relmap's scripts.
checkouts='{"relmap.yml": ["homebrew"], "release.yml": ["publish", "verify"]}'

# yaml_json FILE: the YAML document as JSON.
yaml_json() {
  if yq --version 2>/dev/null | grep -q mikefarah; then
    yq -p=yaml -o=json "$1"
  elif command -v ruby >/dev/null; then
    ruby -ryaml -rjson -e 'puts JSON.generate(YAML.safe_load(File.read(ARGV[0])))' "$1"
  elif python3 -c 'import yaml' 2>/dev/null; then
    python3 -I -c 'import json, sys, yaml; print(json.dumps(yaml.safe_load(open(sys.argv[1]))))' "$1"
  else
    echo "test.sh: needs yq, ruby, or python3 with PyYAML, to read YAML" >&2
    exit 2
  fi
}

# problems DIR: one line per way the workflows of DIR break the rule.
problems() {
  local file
  for file in "$1"/*.yml "$1"/*.yaml; do
    [ -f "$file" ] || continue
    yaml_json "$file" | jq -r --arg file "$(basename "$file")" \
      --argjson reading "$reading" --argjson writing "$writing" \
      --argjson checkouts "$checkouts" '
      # The expressions GitHub evaluates: what ${{ }} holds, and an `if`.
      def expressions: [paths(strings) as $p | getpath($p) | . as $s
        | if $p[-1] == "if" then $s else ($s | match("\\$\\{\\{[\\s\\S]*?\\}\\}"; "g").string) end] | .[];
      # Every mention of the secrets context there: a name, or "all of
      # them" where none follows (toJSON(secrets), secrets[...]). GitHub
      # reads the names without regard to case. Text in quotes names none.
      def named: [expressions
        | gsub("\u0027[^\u0027]*\u0027"; "\u0027\u0027")
        | match("(?<![A-Za-z0-9_.-])secrets(?:\\s*\\.\\s*([A-Za-z_][A-Za-z0-9_-]*))?"; "gi")
        | (.captures[0].string // "all of them") | if . == "all of them" then . else ascii_upcase end] | unique;
      def beyond: named - $reading | .[];
      # The actions a publishing job may take from a path: relmap'"'"'s own
      # release and main-build actions, from its checkout of relmap, or in
      # the workflows of relmap itself from its own.
      def own: test("^\\./\\.relmap-workflow/\\.github/actions/(release-|main-build)")
        or (($file == "release.yml" or $file == "ci.yml") and test("^\\./\\.github/actions/release-"));
      # A checkout of the repository itself, not of relmap beside it.
      def checkout: ((.uses // "") | startswith("actions/checkout@")) and ((.with.path // "") != ".relmap-workflow");
      # A command that builds, installs or runs what a repository holds,
      # where a command starts; what is in quotes is text.
      def builds: gsub("\"[^\"]*\"|\u0027[^\u0027]*\u0027"; "\"\"")
        | test("(^|[\\n;&|({]|\\b(then|do|else|exec|sudo|env|time))[ \\t]*([A-Za-z_][A-Za-z0-9_]*=[^ \\t\\n]*[ \\t]+)*(\\./|(bash|sh|source|\\.)[ \\t]+[A-Za-z0-9_./-]*/|(relmap|cargo|go|npx|pnpm|yarn|bun|node|deno|make|just|python3?|pip3?|uv|ruby|mvn|gradle)([ \\t\\n]|$)|npm (ci|i|install|run|exec|test)\\b|docker (build|run|compose)\\b)");
      ($writing[$file] // []) as $publishing
      | ($checkouts[$file] // []) as $readers
      | .permissions as $default
      | (del(.jobs) | beyond | "\($file): every job gets the secret \(.)"),
        ($publishing - (.jobs | keys) | .[] | "\($file): \(.) is listed as publishing, and is no job"),
        (.jobs | to_entries[] | .key as $job | .value
          | if $publishing | index($job) then
              (.steps[]? | (.uses // "") | select(startswith("./") and (own | not))
                | "\($file): \($job) publishes, and uses \(.)"),
              (if $readers | index($job) then empty
                else .steps[]? | select(checkout) | "\($file): \($job) publishes, and checks out the repository" end),
              (.steps[]? | (.run // "") | select(builds)
                | "\($file): \($job) publishes, and runs a build or an action of the repository")
            else
              (beyond | "\($file): \($job) runs the repository'"'"'s code, and names the secret \(.)"),
              (if .secrets == "inherit" then "\($file): \($job) passes every secret on" else empty end),
              # A call grants what the jobs of the called workflow split;
              # one beside this file is held to the rule itself.
              (if (.uses // "") | startswith("./.github/workflows/") then empty
                else (if has("permissions") then .permissions else $default end)
                  | if type == "object" then to_entries[] | select(.value == "write") | "\(.key): write"
                    elif . == "read-all" then empty
                    else "permissions it does not name" end
                  | "\($file): \($job) runs the repository'"'"'s code, and has \(.)"
                end)
            end)'
  done
}

report() {
  local name="$1" verdict="$2"
  echo "$name: $verdict"
  [ "$verdict" = ok ] || failures=$((failures + 1))
}

problems "$here" >"$work/found"
if [ -s "$work/found" ]; then
  report "jobs that run a repository's code only read" FAIL
  sed 's/^/  | /' "$work/found"
  cat <<'END'
  A job that runs the repository's code reads only: move the step that
  writes or needs the secret to a job of its own, which takes what was
  built as files, and list that job in `writing` in .github/workflows/test.sh.
  A listed job builds nothing: move the build out of it. A secret that
  only reads belongs in `reading` there.
END
else
  report "jobs that run a repository's code only read" ok
fi

# broken NAME PATTERN FILE JOB LINES: a copy of FILE whose JOB begins
# with LINES must break the rule, with a line matching
# PATTERN. JOB `-` puts LINES before `jobs:` instead, `+` puts a job
# before the others, `NAME=` renames the job NAME to LINES, and `NAME:`
# puts LINES in place of its first line. A FILE of its own is LINES.
broken() {
  local name="$1" pattern="$2" file="$3" job="$4" lines="$5"
  rm -rf "$work/broken" && mkdir "$work/broken"
  if [ ! -f "$here/$file" ]; then
    printf '%s\n' "$lines" >"$work/broken/$file"
  else
    LINES_IN="$lines" awk -v job="$job" '
    job == "-" && /^jobs:$/ { print ENVIRON["LINES_IN"] }
    on && job ~ /:$/ && index($0, "  " job) == 1 { print ENVIRON["LINES_IN"]; next }
    on && job ~ /=$/ && index($0, "  " substr(job, 1, length(job) - 1) ":") == 1 { print "  " ENVIRON["LINES_IN"] ":"; next }
    { print }
    /^jobs:$/ { on = 1 }
    /^jobs:$/ && job == "+" { print ENVIRON["LINES_IN"] }
    on && job !~ /^[-+]?$/ && index($0, "  " job ":") == 1 { print ENVIRON["LINES_IN"] }' \
    "$here/$file" >"$work/broken/$file"
  fi
  if cmp -s "$here/$file" "$work/broken/$file"; then
    report "caught: $name" "FAIL (the edit changed nothing: $file has no job ${job%[:=]}, so name one it has in this case)"
    return
  fi
  problems "$work/broken" >"$work/broken.found"
  if grep -q -- "$pattern" "$work/broken.found"; then
    report "caught: $name" ok
  else
    report "caught: $name" "FAIL (no line matches: $pattern)"
    sed 's/^/  | /' "$work/broken.found"
  fi
}
# A key of its own, since a job may have an env already.
# shellcheck disable=SC2016 # GitHub expands the expression, not the shell
naming() { printf '    planted: ${{ %s }}' "$1"; }
for job in check macos plan build; do
  broken "the App's key in $job" "relmap.yml: $job .* names the secret RELMAP_APP_KEY" relmap.yml "$job" "$(naming secrets.RELMAP_APP_KEY)"
done
broken "a release token where a build runs" "build .* names the secret RELMAP_RELEASE_TOKEN" relmap.yml build "$(naming 'secrets.RELMAP_RELEASE_TOKEN || github.token')"
broken "a secret in lower case" "check .* names the secret NPM_TOKEN" relmap.yml check "$(naming secrets.npm_token)"
broken "a secret by index" "check .* names the secret all of them" relmap.yml check "$(naming "secrets['NPM_TOKEN']")"
broken "every secret at once" "check .* names the secret all of them" relmap.yml check "$(naming 'toJSON(secrets)')"
# shellcheck disable=SC2016 # as above
broken "a secret for the whole workflow" "every job gets the secret NPM_TOKEN" relmap.yml - 'env:
  PLANTED: ${{ secrets.NPM_TOKEN }}'
broken "a secret in the build of main" "main-build.yml: build .* names the secret RELMAP_APP_KEY" main-build.yml build "$(naming secrets.RELMAP_APP_KEY)"
broken "a secret in relmap's own archives" "release.yml: archives .* names the secret RELMAP_APP_KEY" release.yml archives "$(naming secrets.RELMAP_APP_KEY)"
broken "a new job that writes" "relmap.yml: extra .* has contents: write" relmap.yml + '  extra:
    runs-on: ubuntu-latest
    permissions:
      contents: write
    steps:
      - run: relmap check'
broken "a job with every permission" "extra .* has permissions it does not name" relmap.yml + '  extra:
    runs-on: ubuntu-latest
    permissions: write-all
    steps:
      - run: relmap check'
broken "a call out that writes" "extra .* has contents: write" relmap.yml + '  extra:
    uses: octocat/tools/.github/workflows/build.yml@v1
    permissions:
      contents: write'
# shellcheck disable=SC2016 # as above
broken "a workflow named .yaml" "other.yaml: build .* names the secret NPM_TOKEN" other.yaml "" 'jobs:
  build:
    runs-on: ubuntu-latest
    permissions: {}
    env:
      PLANTED: ${{ secrets.NPM_TOKEN }}
    steps:
      - run: make'
# step LINE: a publishing job of its own name, in place of cleanup.
step() { printf '  cleanup:\n    runs-on: ubuntu-latest\n    steps:\n      - %s\n  tidied:' "$1"; }
while IFS='|' read -r name line; do
  broken "a publishing job that $name" "relmap.yml: cleanup publishes, and" relmap.yml cleanup: "$(step "$line")"
done <<'END'
takes the repository's own action|uses: ./.github/actions/build
installs relmap|uses: ./.relmap-workflow/.github/actions/setup-relmap
reads private dependencies|uses: ./.relmap-workflow/.github/actions/dependency-access
runs a script of the repository|run: ./scripts/build.sh
runs a relmap action|run: set -e; relmap --root . run site.build
builds|run: cd site && npm ci
builds with go|run: CGO_ENABLED=0 go build ./...
sources a script|run: bash scripts/build.sh
checks the repository out|uses: actions/checkout@v7
END
# What a job may do: none of it is a break.
rm -rf "$work/allowed" && mkdir "$work/allowed"
cat >"$work/allowed/main-build.yml" <<'END'
on: push
jobs:
  publish:
    steps:
      - run: echo "done; make sure the tag exists (go to the logs)"
END
cat >"$work/allowed/other.yml" <<'END'
on: push
jobs:
  scan:
    if: contains(github.event.head_commit.message, 'secrets')
    name: Scan for committed secrets
    runs-on: ubuntu-latest
    permissions:
      contents: read
    env:
      GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}
      DEPENDENCIES: ${{ secrets.RELMAP_DEPENDENCY_TOKEN || github.token }}
      KEY: ${{ hashFiles('config/secrets.yaml') }}
    steps:
      - run: |
          # no secrets here
          cat config/secrets.yaml
END
if [ -z "$(problems "$work/allowed")" ]; then
  report "a job that only reads, and speaks of secrets, passes" ok
else
  report "a job that only reads, and speaks of secrets, passes" FAIL
  problems "$work/allowed" | sed 's/^/  | /'
fi
broken "a publishing job renamed" "publish is listed as publishing, and is no job" main-build.yml publish= release

if [ "$failures" -gt 0 ]; then
  echo "$failures case(s) failed"
  exit 1
fi
echo "every case passed"
