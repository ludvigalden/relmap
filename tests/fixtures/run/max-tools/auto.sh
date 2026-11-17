# Runs the five holders with no --max-tools and says whether as many
# ran at once as the default allows (the processors this run may use,
# as --help shows it), capped by the five there are.
default=$(relmap check --help | awk '
    /--max-tools/ { on = 1 }
    on && /^ *-/ && !/--max-tools/ { exit }
    on && match($0, /\[default: [0-9]+\]/) { print substr($0, RSTART + 10, RLENGTH - 11); exit }
')
relmap check >check.out 2>&1 || { echo "check failed"; cat check.out; exit 1; }
peak=$(awk '/^start/{l++; if (l>p) p=l} /^end/{l--} END{print p+0}' "$HOLDLOG")
want=$default
[ "$want" -gt 5 ] && want=5
if [ "$peak" = "$want" ]; then echo "peak is the default (capped at 5)"; else echo "peak $peak, default $default"; fi
