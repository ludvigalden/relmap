# The root attributes file, copied after the base commit so that the
# base is the other cases'; then the stub, first on the case's PATH.
cp lfs-attributes .gitattributes
cp lfs-stub "$LFS_STUB_DIR/bin/git-lfs"
chmod +x "$LFS_STUB_DIR/bin/git-lfs"
