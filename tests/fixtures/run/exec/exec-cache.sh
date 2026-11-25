# `tools exec` gives the tool the cache a check task of it gets, with
# the tool's declared environment; --plain sets none of it. A cache
# variable the caller sets keeps the caller's value, and a variable the
# tool's task-env-drop names reaches the tool though no task sees it.
set -eu
RT_FLAGS=1
export RT_FLAGS
relmap check > check.out 2>&1
task=$(cat build.log)
sed 's/^RT_FLAGS=$/RT_FLAGS is not set/; s/^/task: /' flags.log
RT_DROPPED=1
export RT_DROPPED
relmap tools exec rt -- env RT_BUILD RT_MODE RT_DROPPED RT_FLAGS RT_SCRATCH > exec.out
if [ "$(sed -n 1p exec.out)" = "$task" ]; then echo "exec: the task's cache"; else echo "exec: another cache"; fi
sed -n '2,$p' exec.out | sed 's/^/exec: /'
RT_BUILD="$PWD/mine" relmap tools exec rt -- env RT_BUILD | sed "s|$PWD|.|; s/^/caller's: /"
relmap tools exec --plain rt -- env RT_BUILD RT_MODE RT_DROPPED | sed 's/^/plain: /'
relmap tools exec --plain rt -- --version | sed 's/^/plain: /'
