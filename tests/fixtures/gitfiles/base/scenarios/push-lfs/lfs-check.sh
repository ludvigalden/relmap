# What the hook gave `git lfs pre-push`: git's two arguments to the
# hook, and the push line as git wrote it (a local sha, a remote sha).
[ "$(tr '\n' ' ' < "$LFS_STUB_DIR/git-lfs-args")" = "pre-push origin remote.git " ] || {
    echo "git-lfs was given: $(cat "$LFS_STUB_DIR/git-lfs-args")"
    exit 1
}
set -- $(cat "$LFS_STUB_DIR/git-lfs-stdin")
[ "$#" = 4 ] || { echo "the push line has $# words"; exit 1; }
[ "$1 $3" = "refs/heads/main refs/heads/main" ] || {
    echo "the push line reads: $1 $2 $3 $4"
    exit 1
}
[ "${#2}" = 40 ] && [ "${#4}" = 40 ]
