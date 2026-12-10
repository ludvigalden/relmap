# Runs the real WASI tools relmap's built-in library serves, on the tiny
# modules beside this script. Nothing is stubbed: the tools are fetched
# once into this case's own store, each download checked against its
# digest, and so this script needs the network. Every line it prints
# is one observation: a tool's exit code, or what it wrote.
set -u
served() {
    relmap tools path --builtin "$1" | sed -n 's/^exe .* path //p'
}
wasmtime=$(served wasm.wasmtime@51.0.1)
wasm_opt=$(served wasm.wasm-opt@133)
[ -x "$wasmtime" ] || { echo "wasmtime: not served"; exit 1; }
[ -x "$wasm_opt" ] || { echo "wasm-opt: not served"; exit 1; }
"$wasmtime" --version | sed 's/ (.*//; s/^/wasmtime: /'
"$wasm_opt" --version | sed 's/ (.*//; s/^/wasm-opt: /'

# A module's stdout and its proc_exit code are the process's.
out=$("$wasmtime" run hello.wat); code=$?
echo "hello: stdout=$out exit=$code"

# Fuel runs out as a trap, which exits 134.
err=$("$wasmtime" run -W fuel=1000 spin.wat 2>&1); code=$?
echo "fuel: exit=$code"
echo "$err" | grep -o 'wasm trap: all fuel consumed by WebAssembly' | sed 's/^/fuel: /'

# A timeout interrupts the guest, with the same exit code.
err=$("$wasmtime" run -W timeout=1s spin.wat 2>&1); code=$?
echo "timeout: exit=$code"
echo "$err" | grep -o 'wasm trap: interrupt' | sed 's/^/timeout: /'

# max-memory-size refuses a grow past it: the module sees -1 and exits 3.
"$wasmtime" run grow.wat; echo "grow unlimited: exit=$?"
"$wasmtime" run -W max-memory-size=1048576 grow.wat; echo "grow limited: exit=$?"

# wasm-opt reads the module, validates it, writes an optimized one; that
# one runs as the original did.
"$wasm_opt" -O1 hello.wat -o hello.opt.wasm; echo "wasm-opt -O1: exit=$?"
"$wasm_opt" hello.opt.wasm --print > /dev/null; echo "wasm-opt validates the output: exit=$?"
out=$("$wasmtime" run hello.opt.wasm); code=$?
echo "optimized: stdout=$out exit=$code"
printf '\0asm\1\0\0\0\377' > broken.wasm
"$wasm_opt" broken.wasm -o /dev/null > /dev/null 2>&1; [ $? -ne 0 ] && echo "wasm-opt refuses a broken module"
