# Makes the two links of the payload: x/s names its parent, and t goes
# through x/s, so as written it stays inside and as followed it leaves.
set -eu
ln -s .. payload/top/x/s
ln -s x/s/../.. payload/top/t
