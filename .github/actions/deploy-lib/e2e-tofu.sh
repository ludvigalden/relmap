#!/usr/bin/env bash
# e2e.sh's first three steps (first deploy, the soak, production after
# it) with real OpenTofu in place of the fake cloud: the terraform
# library's tofu-deploy action from relmap's tool store, the local
# backend, and the terraform_data stack of e2e/tofu/infra/stack, which
# downloads no provider. relmap's store fetches OpenTofu itself, so this
# needs the network, and runs only when asked:
#
#   RELMAP_E2E_TOFU=1 RELMAP_BIN=/path/to/relmap .github/actions/deploy-lib/e2e-tofu.sh
#
# Without RELMAP_E2E_TOFU=1 it refuses (exit 2) rather than pass on
# nothing.
set -euo pipefail

if [ "${RELMAP_E2E_TOFU:-}" != 1 ]; then
  echo "e2e-tofu: set RELMAP_E2E_TOFU=1 to run it: it fetches OpenTofu into relmap's store over the network" >&2
  exit 2
fi
RELMAP_E2E_VARIANT=tofu exec "$(cd "$(dirname "$0")" && pwd)/e2e.sh"
