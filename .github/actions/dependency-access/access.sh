#!/usr/bin/env bash
# Gives git, and cargo through it, read access to private GitHub
# repositories a build depends on. See README.md beside this file.
#
#   DEPENDENCY_TOKEN=… DEPENDENCY_REPOSITORIES=… DEPENDENCY_OWNER=… access.sh
#
# The token goes into a git credential store file (mode 0600) under
# RUNNER_TEMP that only github.com's credential helper names, so git
# sends it only to github.com and only when a fetch is refused without
# it; it is never printed. Cargo is told to fetch through git
# (CARGO_NET_GIT_FETCH_WITH_CLI), since its own fetcher reads no
# credential store.
set -euo pipefail

token="${DEPENDENCY_TOKEN:-}"
repositories="${DEPENDENCY_REPOSITORIES:-}"
if [ -z "$token" ]; then
  if [ -n "$repositories" ]; then
    echo "::error title=relmap dependency-access::dependency-repositories names $repositories${DEPENDENCY_OWNER:+ of $DEPENDENCY_OWNER} and no token reads them: give the secret RELMAP_DEPENDENCY_TOKEN, a fine-grained token with Contents read on them and nothing else" >&2
    exit 1
  fi
  echo "dependency access: none asked for"
  exit 0
fi
case "$token" in
  *[[:space:]@:/]*)
    echo "::error title=relmap dependency-access::the dependency token holds a character a token never does" >&2
    exit 1
    ;;
esac

store="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/relmap-dependency-credentials"
(umask 077 && printf 'https://x-access-token:%s@github.com\n' "$token" >"$store")
git config --global --replace-all credential.https://github.com.helper ""
git config --global --add credential.https://github.com.helper "store --file=$store"
if [ -n "${GITHUB_ENV:-}" ]; then
  echo "CARGO_NET_GIT_FETCH_WITH_CLI=true" >>"$GITHUB_ENV"
fi
echo "dependency access: github.com reads through the dependency token${repositories:+ ($repositories)}; cargo fetches with git"
