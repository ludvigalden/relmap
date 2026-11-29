# git-lfs was not started: it recorded nothing.
[ ! -e "$LFS_STUB_DIR/git-lfs-args" ] || {
    echo "git-lfs was given: $(cat "$LFS_STUB_DIR/git-lfs-args")"
    exit 1
}
