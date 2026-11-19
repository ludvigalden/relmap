# Runs one relmap command line over every repository one root at a
# time, at the verb's default, and eight at once. What is written and
# the exit must not differ: output is root by root in root order
# however the roots ran.
set -u
tree=$(pwd -P)
relmap "$@" --roots "$tree/repos/*" --max-roots 1 >serial.out 2>serial.err
echo "$?" >serial.exit
relmap "$@" --roots "$tree/repos/*" >default.out 2>default.err
echo "$?" >default.exit
relmap "$@" --roots "$tree/repos/*" --max-roots 8 >wide.out 2>wide.err
echo "$?" >wide.exit
for way in default wide; do
    for part in out err exit; do
        cmp "serial.$part" "$way.$part" || exit 1
    done
done
echo "same order exit=$(cat serial.exit)"
grep '^root ' serial.err
