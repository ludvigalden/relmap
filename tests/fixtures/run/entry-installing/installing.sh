# A check that may install nothing, run while another relmap installs
# the tool it needs: the tool is said to be busy, named, and not
# missing. Once that install is done, the same check is clean.
set -eu
git init -q -b main && git add -A && git commit -q -m base
relmap tools install demo.rt > install.log 2>&1 &
installer=$!
while [ ! -e ../installing ] && kill -0 "$installer" 2>/dev/null; do sleep 0.1; done
code=0
relmap check --no-install > /dev/null 2> busy.err || code=$?
echo "while installing: exit $code"
grep -e 'RELMAP-' -e 'withheld' -e 'vacuous' busy.err || true
echo "tool-missing said: $(grep -c 'tool-missing' busy.err || true)"
touch ../let-go
wait "$installer"
code=0
relmap check --no-install > /dev/null 2> done.err || code=$?
echo "once installed: exit $code"
