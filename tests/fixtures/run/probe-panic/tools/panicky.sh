#!/bin/sh
# A version probe that panics as a Rust program does, with a backtrace
# when RUST_BACKTRACE asks for one.
echo "thread 'main' panicked at src/main.rs:1:1:" >&2
echo "it broke" >&2
if [ "$RUST_BACKTRACE" = 1 ]; then
    echo "stack backtrace:" >&2
    echo "   0: frame_zero" >&2
    echo "   1: frame_one" >&2
else
    echo "note: run with \`RUST_BACKTRACE=1\` environment variable to display a backtrace" >&2
fi
exit 101
