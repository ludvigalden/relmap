# A stand-in compiler: it builds src/marker.txt into an executable in
# the build directory of the checkout's own cache, and names what it
# made in a JSON line, as cargo's messages do. The executable prints
# the marker and exits with the code it is given. Source it cannot
# read is a compiler error, and nothing is built.
set -eu
out=${DEMO_BUILD_DIR:?DEMO_BUILD_DIR, the checkout cache, is not set}
mkdir -p "$out"
if grep -q 'syntax error' src/marker.txt; then
    echo "src/marker.txt:1:1: error: expected a marker, found a syntax error"
    exit 1
fi
marker=$(cat src/marker.txt)
printf '#!/bin/sh\necho "%s"\nexit "${1:-0}"\n' "$marker" > "$out/demo-bin.new"
chmod +x "$out/demo-bin.new"
mv "$out/demo-bin.new" "$out/demo-bin"
printf '{"reason":"artifact","target":{"name":"demo-bin"},"executable":"%s"}\n' "$out/demo-bin"
