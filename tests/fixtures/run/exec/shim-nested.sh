# A tool relmap became runs its own executables from other directories,
# as cargo runs rustc from each dependency's: through a shim they stay
# the tool of the root it was resolved for, in the environment the tool
# hands them, while another tool's name resolves where it is run. hrt
# stands for rustup's proxies: its version is HRT_TOOLCHAIN, else the
# nearest hrt-toolchain file, and `hrt exec` runs a command with
# HRT_TOOLCHAIN set to it. Roots c and d pin 1.0.0 and 2.0.0; a recipe
# they never use gives hrt's names a shim, as rust.cargo's does.
set -eu
tree=$PWD
mkdir -p hostbin c/map d/map
cat > hostbin/hrt <<'TOOL'
#!/bin/sh
v=${HRT_TOOLCHAIN:-}
if [ -z "$v" ]; then
    d=$PWD
    while [ "$d" != / ] && [ ! -f "$d/hrt-toolchain" ]; do d=$(dirname "$d"); done
    [ -f "$d/hrt-toolchain" ] && v=$(cat "$d/hrt-toolchain")
fi
case "${1:-}" in
    --version) echo "hrt ${v:-none}" ;;
    exec) shift; HRT_TOOLCHAIN=$v; export HRT_TOOLCHAIN; exec "$@" ;;
esac
TOOL
cp hostbin/hrt hostbin/hrt-extra
chmod +x hostbin/hrt hostbin/hrt-extra
for root in c:1.0.0 d:2.0.0; do
    name=${root%%:*}
    echo "${root#*:}" > "$name/hrt-toolchain"
    cat > "$name/map/root.kdl" <<MAP
repo $name {
    area "."
    tool hrt {
        version "hrt" "--version" match=#"hrt (?<version>\S+)"#
        pin line "hrt-toolchain" #"^(?<version>\S+)$"#
        env-drop HRT_TOOLCHAIN
        provide host "hrt" "hrt-extra"
        provide recipe {
            run "sh" "-c" "exit 1"
            bin hrt "bin/hrt"
            bin hrt-extra "bin/hrt-extra"
        }
    }
}
MAP
done
relmap tools shims --out "$tree/shims" --root "$tree" --root "$tree/c" --root "$tree/d" > shims.out
PATH="$tree/shims:$tree/hostbin:$PATH"
export PATH
echo "d alone: $(cd d && hrt-extra --version)"
echo "c's hrt, in d: $(cd c && hrt exec sh -c 'cd ../d && hrt-extra --version')"
echo "c's hrt, hrt in d: $(cd c && hrt exec sh -c 'cd ../d && hrt --version')"
# A second tool of the same version provides the names: they are still
# c's, asked for the first time from d.
sed '/area/d; s/tool hrt {/tool hrt-too {/' c/map/root.kdl > c/map/too.kdl
echo "c's hrt of two tools, in d: $(cd c && hrt exec sh -c 'cd ../d && hrt-extra --version')"
rm c/map/too.kdl
echo "c's hrt, another tool at the top: $(cd c && hrt exec sh -c 'cd .. && stub --version')"
