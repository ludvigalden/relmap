#!/bin/sh
# Edits the body of three of the generated test files and adds a test
# to none of them.
set -eu
for i in 1 2 3; do
    printf 'package many\n\nimport "testing"\n\nfunc TestCase%s(t *testing.T) { t.Log("edited") }\n' "$i" >"pkg/many/case${i}_test.go"
done
