# The read-only input wasmtime's command line cannot give, and what a
# Linux host can: the served wasmtime 51.0.1 runs create.wat, a guest
# that creates a file in its one preopened directory, three ways. A
# plain `--dir` lets it create the file; a `::ro` after the guest name
# is accepted and still lets it; inside an unprivileged user and mount
# namespace (`unshare -rm`) whose bind mount of the directory is
# remounted read-only, the kernel refuses the write whatever wasmtime
# grants, so the guest's path_open fails and nothing is made. The last
# needs a Linux host that allows unprivileged user namespaces, and like
# wasi.sh the network, to fetch wasmtime.
set -u
wasmtime=$(relmap tools path --builtin wasm.wasmtime@51.0.1 | sed -n 's/^exe .* path //p')
[ -x "$wasmtime" ] || { echo "wasmtime: not served"; exit 1; }
made() { if [ -e "$1/made.txt" ]; then echo made; else echo none; fi; }

mkdir -p plain suffixed mounted
"$wasmtime" run --dir plain::/data create.wat
echo "plain --dir: exit=$? file=$(made plain)"
"$wasmtime" run --dir suffixed::/data::ro create.wat
echo "::ro suffix: exit=$? file=$(made suffixed)"
unshare -rm sh -c '
    mount --bind "$1" "$1" && mount -o remount,bind,ro "$1" || exit 90
    exec "$2" run --dir "$1::/data" create.wat
' sh "$PWD/mounted" "$wasmtime"
code=$?
[ "$code" -ne 0 ] && [ "$code" -ne 90 ] && code=refused
echo "read-only bind mount: exit=$code file=$(made mounted)"
