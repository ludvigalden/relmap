#!/bin/sh
# Writes N Go test files of one test each under pkg/many: the tests a
# repository committed before the rule.
set -eu
n=$1
mkdir -p pkg/many
i=1
while [ "$i" -le "$n" ]; do
    printf 'package many\n\nimport "testing"\n\nfunc TestCase%s(t *testing.T) {}\n' "$i" >"pkg/many/case${i}_test.go"
    i=$((i + 1))
done
