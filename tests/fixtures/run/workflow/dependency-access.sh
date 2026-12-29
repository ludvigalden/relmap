# Runs the dependency-access action's script ($1) with no network, in
# the case's own home: no token, repositories without one, a token, and
# a token no token could be. After the token, what git's credential
# helpers hand out for github.com and for another host, the job's
# environment file, the store file's mode, and that nothing printed it.
access=$1
export HOME="$PWD/home" RUNNER_TEMP="$PWD/runner" GITHUB_ENV="$PWD/github-env"
export GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0
mkdir -p "$HOME" "$RUNNER_TEMP"
: >"$GITHUB_ENV"
token=fixture-token-0123456789

asked() { printf 'protocol=https\nhost=%s\npath=%s\n\n' "$1" "$2" | git credential fill 2>/dev/null; }

DEPENDENCY_TOKEN="" DEPENDENCY_REPOSITORIES="" bash "$access" >out 2>&1
echo "no token: exit=$? $(cat out)"
echo "no token, config: $(git config --global --get-all credential.https://github.com.helper || echo none)"

DEPENDENCY_TOKEN="" DEPENDENCY_REPOSITORIES="webprobe" bash "$access" >out 2>&1
echo "repositories, no token: exit=$? $(grep -c 'RELMAP_DEPENDENCY_TOKEN' out) error(s)"

DEPENDENCY_TOKEN="" DEPENDENCY_REPOSITORIES="webprobe" DEPENDENCY_OWNER="ludvigalden" bash "$access" >out 2>&1
echo "repositories of an owner, no token: exit=$? $(grep -c 'webprobe of ludvigalden' out) error(s)"

DEPENDENCY_TOKEN="bad token" bash "$access" >out 2>&1
echo "a token with a space: exit=$?"

DEPENDENCY_TOKEN="$token" DEPENDENCY_REPOSITORIES="webprobe" bash "$access" >out 2>&1
echo "token: exit=$? $(cat out)"
grep -q "$token" out && echo "token: PRINTED"
# Twice is the same as once.
DEPENDENCY_TOKEN="$token" bash "$access" >/dev/null 2>&1
echo "helpers: $(git config --global --get-all credential.https://github.com.helper | wc -l)"

answer=$(asked github.com ludvigalden/webprobe.git)
case "$answer" in
  *"username=x-access-token"*"password=$token"*) echo "github.com: the token" ;;
  *) echo "github.com: no token" ;;
esac
other=$(asked example.com some/repo.git) && echo "example.com: $other" || echo "example.com: nothing"
echo "env: $(sort -u "$GITHUB_ENV")"
store="$RUNNER_TEMP/relmap-dependency-credentials"
[ -n "$(find "$store" -perm 600)" ] && echo "store mode: 600" || echo "store mode: not 600"
