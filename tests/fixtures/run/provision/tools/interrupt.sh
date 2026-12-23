# Interrupts a check whose tool is being installed, and says how the
# run ended and whether the installer still runs.
set -eu
mkdir -p map.local
cat > tools/install.sh << 'X'
echo $$ > "$(dirname "$0")/../map.local/installer"
exec sleep 60
X
relmap check > map.local/out 2>&1 &
run=$!
while [ ! -s map.local/installer ]; do sleep 0.05; done
kill -TERM "$run"
code=0
wait "$run" || code=$?
echo "ended: $code"
if kill -0 "$(cat map.local/installer)" 2> /dev/null; then
    echo "installer: running"
else
    echo "installer: gone"
fi
