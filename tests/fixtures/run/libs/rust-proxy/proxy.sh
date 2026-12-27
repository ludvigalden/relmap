#!/bin/sh
# A rustup proxy: the toolchain RUSTUP_TOOLCHAIN names, else the one in
# effect where it runs, which is the pinned one in the repository alone.
# It knows the names PROXY_HAS lists and no other, whichever executable
# it is called as. PROXY_DEFAULT is the version of the default one.
in=$RUSTUP_TOOLCHAIN
if [ -z "$in" ]; then
    [ -f rust-toolchain.toml ] && in=pinned || in=default
fi
case " pinned default $PROXY_HAS " in
*" $in "*) ;;
*)
    echo "error: toolchain '$in' is not installed" >&2
    exit 1
    ;;
esac
if [ "$1" = outside ]; then
    cd "${TMPDIR:-/tmp}" && exec "$0" from
fi
if [ "$1" = from ]; then
    echo "ran on: $in"
    exit 0
fi
case $in in
default) echo "cargo ${PROXY_DEFAULT:-1.99.0}" ;;
*) echo "cargo 1.100.0" ;;
esac
