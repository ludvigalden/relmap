# A text file of the bytes the first argument names, in lines of
# zeros, written to src/large.txt.
awk -v n="$1" 'BEGIN {
    while (n > 100) { printf "%099d\n", 0; n -= 100 }
    line = ""
    for (i = 1; i < n; i++) line = line "0"
    print line
}' > src/large.txt
