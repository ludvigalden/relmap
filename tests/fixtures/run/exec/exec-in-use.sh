# Which of two tools a name is follows the files of the moment, for
# every name without an answer: what another name was settled to before,
# or that none was in use then, decides nothing.
set -u
rm map/base.kdl map/exec.kdl
cp variants/in-use.kdl map/repo.kdl
says() { echo "$1: $(relmap tools exec "$2" --version 2>&1 | tail -n 1)"; }
relmap tools exec rt --version > /dev/null 2>&1
echo "neither in use: exit $?"
echo text > a.one
says "one alone" rt
mv a.one a.two
says "two alone, by the other name" rt-extra
