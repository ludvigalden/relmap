#!/bin/sh
# Names cases whose ids hold what a shell and a path would split or
# read: a space, `::`, brackets, a percent sign, a slash. Prints what
# the engine was handed and how the run ended.
relmap test --no-evidence --json \
    --case 'demo.scenarios::two words' \
    --case 'demo.scenarios::mod::test::name' \
    --case 'demo.scenarios::param[x]' \
    --case 'demo.scenarios::100%' \
    --case 'demo.scenarios::dir/sub/leaf' >run.out 2>run.err
echo "exit $?"
cat handed.txt
grep -c '"type":"case","suite":"demo.scenarios"' run.out
grep -o '"case":"two words","batch":"[^"]*","selected":true,"status":"passed"' run.out
