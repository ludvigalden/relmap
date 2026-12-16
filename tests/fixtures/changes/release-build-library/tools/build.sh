# A stand-in compiler: handed `.`, it builds wren into fixtures/build,
# an executable that answers --version with the version in VERSION;
# handed lib/wrenlib, it builds that unit's shared library, libwren.so,
# whose ELF header names the machine MACHINE holds (x86_64 unless the
# file says otherwise). It names what it made in a JSON line, as cargo's
# messages do, the library with an rlib beside it as cargo's outputs of
# a cdylib and rlib crate are. Its arguments are logged to
# fixtures/build-args.txt.
set -eu
mkdir -p fixtures/build
printf '%s\n' "$*" >>fixtures/build-args.txt
for unit in "$@"; do
    case "$unit" in
    lib/wrenlib)
        machine='\076\000'
        if [ -f MACHINE ] && [ "$(cat MACHINE)" = aarch64 ]; then
            machine='\267\000'
        fi
        # shellcheck disable=SC2059
        printf "\177ELF\002\001\001\000\000\000\000\000\000\000\000\000\003\000$machine" \
            >fixtures/build/libwren.so
        : >fixtures/build/libwren.rlib
        printf '{"reason":"artifact","target":{"name":"wren","kind":["rlib","cdylib"]},"filenames":["%s/fixtures/build/libwren.rlib","%s/fixtures/build/libwren.so"],"executable":null}\n' "$PWD" "$PWD"
        ;;
    .)
        version=$(cat VERSION)
        printf '#!/bin/sh\necho "wren %s"\n' "$version" >fixtures/build/wren
        chmod +x fixtures/build/wren
        printf '{"reason":"artifact","target":{"name":"wren","kind":["bin"]},"executable":"%s/fixtures/build/wren"}\n' "$PWD"
        ;;
    esac
done
