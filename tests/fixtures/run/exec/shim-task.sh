# A task's tool, like a tool a shim became, keeps its own executables to
# the root the task resolved them for: a task of c runs c's hrt, which
# runs hrt-extra in d through the shim directory, first on the task's
# PATH (a host tool adds no directory before it), as a host cargo runs
# rustc in a git dependency's checkout. And cargo's fetched sources
# (CARGO_HOME's git/checkouts and registry/src) are never a root, though
# a dependency there has a map: a shim there runs the next executable of
# its name, in the environment the build hands it. hrt stands for
# rustup's proxies, as in shim-nested.sh; c pins 1.0.0, d and the
# fetched dependencies 2.0.0.
set -eu
tree=$PWD
cargo_home=$tree/cargo-home
git_dep=$cargo_home/git/checkouts/dep-0123456789abcdef/0123456
crate_dep=$cargo_home/registry/src/index.example-0123456789abcdef/dep-2.0.0
mkdir -p hostbin c/map d/map "$git_dep/map" "$crate_dep/map"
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
map() {
    echo "$3" > "$2/hrt-toolchain"
    cat > "$2/map/root.kdl" <<MAP
repo $1 {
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
$4
}
MAP
}
map c c 1.0.0 '    action probe kind=lint tool=c.hrt {
        on repo
        check "hrt" "exec" "sh" "-c" "cd ../d && hrt-extra --version > ../task.out"
    }'
map d d 2.0.0 ''
map gitdep "$git_dep" 2.0.0 ''
map cratedep "$crate_dep" 2.0.0 ''
relmap tools shims --out "$tree/shims" --root "$tree" --root "$tree/c" --root "$tree/d" > shims.out
PATH="$tree/shims:$tree/hostbin:$PATH"
CARGO_HOME=$cargo_home
export PATH CARGO_HOME
echo "d alone: $(cd d && hrt-extra --version)"
(cd c && relmap check --only c.probe > ../check.out 2>&1) || echo "check: exit $?"
echo "c's task, hrt-extra in d: $(cat task.out)"
echo "git dependency alone: $(cd "$git_dep" && hrt --version)"
echo "git dependency under 1.0.0: $(cd "$git_dep" && HRT_TOOLCHAIN=1.0.0 hrt --version)"
echo "registry crate under 1.0.0: $(cd "$crate_dep" && HRT_TOOLCHAIN=1.0.0 hrt-extra --version)"
