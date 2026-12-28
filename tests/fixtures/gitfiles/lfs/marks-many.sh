# What .gitattributes marks, of a file whose lines are more than one
# set of patterns holds, and under one with a blank pattern, which
# matches nothing.
set -eu
{
    echo '*.bin filter=lfs linguist-generated'
    i=0
    while [ "$i" -lt 10000 ]; do
        echo "assets/shot-${i}_*_final_?? filter=lfs"
        i=$((i + 1))
    done
    echo 'data/plain.bin -filter'
} > .gitattributes
mkdir -p data/sub
echo '"" -linguist-generated -filter' > data/sub/.gitattributes
: > data/big.bin
: > data/plain.bin
: > data/sub/big.bin
relmap classify data/big.bin data/plain.bin data/sub/big.bin
