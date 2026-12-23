# Puts the layer's pnpm on the case's PATH.
set -eu
mkdir -p "$1"
cp pnpm.sh "$1/pnpm"
chmod +x "$1/pnpm"
