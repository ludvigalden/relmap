# A stand-in compiler: it builds wren into fixtures/build, an executable
# that answers --version with the version in VERSION, and names what it
# made in a JSON line, as cargo's messages do. Its arguments are logged
# to fixtures/build-args.txt.
set -eu
mkdir -p fixtures/build
printf '%s\n' "$*" >>fixtures/build-args.txt
version=$(cat VERSION)
printf '#!/bin/sh\necho "wren %s"\n' "$version" >fixtures/build/wren
chmod +x fixtures/build/wren
printf '{"reason":"artifact","target":{"name":"wren"},"executable":"%s/fixtures/build/wren"}\n' "$PWD"
