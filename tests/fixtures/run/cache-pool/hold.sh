# Holds the slot it is lent for a while, and says so if another build
# holds it at the same time.
set -eu
if mkdir "$STUB_TARGET/held" 2>/dev/null; then
    echo "$(basename "$PWD") slot=$(basename "$STUB_TARGET")" >> "$LOG"
    sleep 2
    rmdir "$STUB_TARGET/held"
else
    echo "$(basename "$PWD") COLLISION slot=$(basename "$STUB_TARGET")" >> "$LOG"
fi
