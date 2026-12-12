# Runs the real workerd relmap's built-in library serves (the
# cloudflare library's workerd, from its npm package, checked against
# the registry's integrity), so this script needs the network. The
# worker beside it (config.capnp, main.js) runs as `workerd test`: it
# instantiates a WebAssembly module its configuration imports, then
# tries to compile the same module from bytes at run time three ways,
# each of which workerd refuses. Every line printed is an observation.
set -u
workerd=$(relmap tools path --builtin cloudflare.workerd@1.20261210.1 | sed -n 's/^exe .* path //p')
[ -x "$workerd" ] || { echo "workerd: not served"; exit 1; }
"$workerd" --version | head -1 | sed 's/^/version: /'
# The module the configuration imports: add(a, b) -> a + b.
printf '\000asm\001\000\000\000\001\007\001\140\002\177\177\001\177\003\002\001\000\007\007\001\003add\000\000\012\011\001\007\000\040\000\040\001\152\013' > add.wasm
out=$("$workerd" test config.capnp 2>&1); code=$?
echo "test: exit=$code"
echo "$out" | grep -E '^(imported module|new WebAssembly|WebAssembly\.)'
echo "$out" | grep -o '\[ PASS \] main' | sed 's/^/test: /'
