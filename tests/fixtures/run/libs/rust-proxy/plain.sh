#!/bin/sh
# A cargo of its own, no rustup proxy: it reads no RUSTUP_TOOLCHAIN.
if [ "$1" = told ]; then
    echo "told: ${RUSTUP_TOOLCHAIN:-nothing}"
    exit 0
fi
echo "cargo 1.100.0"
