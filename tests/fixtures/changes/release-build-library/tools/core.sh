# Makes the core module, the same bytes on every platform, and names it
# in a JSON line.
set -eu
mkdir -p fixtures/build
printf '\000asm\001\000\000\000' >fixtures/build/core.wasm
printf '{"reason":"made","name":"core","path":"fixtures/build/core.wasm"}\n'
