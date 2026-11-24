#!/bin/sh
# A stand-in for rustup, as the cargo recipe runs it: `toolchain
# install VERSION ...` fills $RUSTUP_HOME with a toolchain whose
# executables are copies of the stub tool, and `target add --toolchain
# VERSION TRIPLE` adds that target's library directory. Every call is
# logged to $STUB_LOG.
if [ -n "$STUB_LOG" ]; then
    echo "rustup $*" >>"$STUB_LOG"
fi
case $(uname -m) in
arm64 | aarch64) arch=aarch64 ;;
*) arch=$(uname -m) ;;
esac
case $(uname -s) in
Darwin) triple=$arch-apple-darwin ;;
*)
    if ldd --version 2>&1 | grep -q musl; then
        triple=$arch-unknown-linux-musl
    else
        triple=$arch-unknown-linux-gnu
    fi
    ;;
esac
case "$1 $2" in
"--version ")
    echo "rustup 1.28.2 (e4f3ad6f8 2025-04-28)"
    ;;
"toolchain install")
    bin="$RUSTUP_HOME/toolchains/$3-$triple/bin"
    mkdir -p "$bin" || exit 1
    for name in cargo rustc rustdoc rustfmt cargo-clippy clippy-driver; do
        cp "$(command -v stub)" "$bin/$name" || exit 1
    done
    ;;
"target add")
    mkdir -p "$RUSTUP_HOME/toolchains/$4-$triple/lib/rustlib/$5/lib"
    ;;
*)
    echo "rustup: unexpected arguments: $*" >&2
    exit 1
    ;;
esac
