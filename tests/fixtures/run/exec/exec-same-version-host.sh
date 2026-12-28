# The kept answer of a name two host tools provide holds only while the
# programs their versions were read from are the ones PATH finds.
set -u
cp variants/same-host.kdl map/same-host.kdl
mkdir early hostbin
program() {
    printf '#!/bin/sh\necho "%s"\n' "$2" > "$1.new"
    chmod +x "$1.new"
    mv "$1.new" "$1"
}
program hostbin/duo-a v1
program hostbin/duo-b v1
program hostbin/duo duo
PATH="$PWD/early:$PWD/hostbin:$PATH"
export PATH
echo "agreed: $(relmap tools exec duo)"
echo "kept: $(relmap tools exec duo)"
program hostbin/duo-a "v2 "
relmap tools exec duo 2>&1
echo "a at 2: exit $?"
program hostbin/duo-a v1
relmap tools exec duo > /dev/null
program early/duo-a v3
relmap tools exec duo 2>&1
echo "a at 3 earlier on PATH: exit $?"
rm early/duo-a
echo "agreed again: $(relmap tools exec duo)"
program hostbin/duo-b "v2 "
relmap tools exec duo 2>&1
echo "b at 2: exit $?"
