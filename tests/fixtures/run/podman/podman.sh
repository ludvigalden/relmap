# Runs the real podman relmap's built-in library serves (the containers
# library's podman, the static podman-static build, checked against its
# digest), so this script needs the network. podman is served as the
# archive lays it out, so the script points it at the rest of its entry
# as any caller does: helpers, PATH, runc and conmon, and the policy
# file for import. It builds a one-file image from the entry's own
# static catatonit (no registry is reached), runs it with no network
# and with memory and CPU limits, and runs a program the image lacks.
# Its images, containers and state are the case's own directory (--root,
# --runroot and --tmpdir: podman reads no variable for them); a cache and
# lock files stay the host's. Without --tmpdir the state is root's
# /run/libpod, and one left there from before the last boot fails every
# run. Needs a Linux host where podman can make a container: as root, or
# rootless with user namespaces and a subordinate id range. Every line
# printed is an observation.
set -u
bin=$(relmap tools path --builtin containers.podman@5.8.11 | sed -n 's/^exe .* path //p')
[ -x "$bin" ] || { echo "podman: not served"; exit 1; }
entry=$(dirname "$(dirname "$(dirname "$(dirname "$bin")")")")
CONTAINERS_HELPER_BINARY_DIR=$entry/usr/local/lib/podman
PODMAN_IGNORE_CGROUPSV1_WARNING=1
PATH=$entry/usr/local/bin:$PATH
export CONTAINERS_HELPER_BINARY_DIR PODMAN_IGNORE_CGROUPSV1_WARNING PATH
podman() {
	"$bin" --runtime "$entry/usr/local/bin/runc" --conmon "$entry/usr/local/lib/podman/conmon" \
		--root "$PWD/storage" --runroot "$PWD/runroot" --tmpdir "$PWD/tmp" "$@"
}
podman --version | sed 's/^/version: /'
mkdir -p rootfs && cp "$entry/usr/local/lib/podman/catatonit" rootfs/
tar -C rootfs -cf rootfs.tar .
podman import -q --signature-policy "$entry/etc/containers/policy.json" rootfs.tar \
	localhost/relmap-probe:1 > /dev/null
echo "import: exit=$?"
out=$(podman run --rm --network none --memory 64m --cpus 1 localhost/relmap-probe:1 /catatonit --version 2>&1)
echo "run: exit=$? stdout=$out"
podman run --rm --network none localhost/relmap-probe:1 /missing > /dev/null 2>&1
echo "run of a missing program: exit=$?"
podman rmi -f localhost/relmap-probe:1 > /dev/null 2>&1
[ -e tmp/alive ] && echo "state: the case's own"
exit 0
