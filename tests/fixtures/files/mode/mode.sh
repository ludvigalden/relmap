# Writes the owned files, makes one executable and edits it, and has
# relmap write it again: the file it puts back keeps its mode.
set -eu
relmap files > /dev/null 2>&1
chmod 755 .stamp
echo edited > .stamp
relmap files
if [ -x .stamp ]; then echo "mode kept"; else echo "mode lost"; fi
