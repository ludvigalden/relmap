#!/bin/sh
# Reads the composed tree twice, with the test layer its map holds and
# with the plain document in its place, and compares every census
# answer byte for byte. Prints the verbs that agree; exits 1 at the
# first that does not.
set -u
out=$(mktemp -d)
ask() {
    name=$1
    shift
    relmap "$@" >"$out/$name.$side.out" 2>"$out/$name.$side.err"
    echo "$?" >"$out/$name.$side.code"
}
census() {
    ask vet vet map
    ask edges list edges
    ask components list components
    ask units list units
    ask parts list parts
    ask selectors list selectors
    ask areas list areas
    ask classify classify
    ask identity identity --json
    ask reach-file reach --json pkg/rs/ledger/src/round.rs
    ask reach-input reach --json input:rates
    ask reach-unit reach --json services/notify
    ask affected affected --path pkg/rs/ledger/src/round.rs
    ask affected-contract affected --path contracts/openapi/api.yaml
    ask fingerprint-gen fingerprint --json tools/tern-gen
    ask fingerprint-tern fingerprint --json tools/tern
    ask fingerprint-api fingerprint --json services/api
    ask versions versions
    ask pending pending --json
    ask latest latest --json
}
side=layered
census
cp fixtures/tests-layer/rules-plain.kdl map/rules.kdl
side=plain
census
status=0
for layered in "$out"/*.layered.*; do
    plain=$(printf '%s' "$layered" | sed 's/\.layered\./.plain./')
    name=$(basename "$layered" | sed 's/\.layered\./ /')
    if cmp -s "$layered" "$plain"; then
        echo "same $name"
    else
        echo "DIFFERS $name"
        diff "$plain" "$layered" | head -20
        status=1
    fi
done
rm -rf "$out"
exit "$status"
