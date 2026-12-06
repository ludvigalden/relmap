# Makes a program in the slot it is lent, with something for the store
# to weigh beside it, and names the program's path.
set -eu
mkdir -p "$STUB_TARGET/bin"
printf '#!/bin/sh\necho ran\n' > "$STUB_TARGET/bin/program"
chmod +x "$STUB_TARGET/bin/program"
head -c 100000 /dev/zero > "$STUB_TARGET/blob"
echo "{\"name\":\"program\",\"path\":\"$STUB_TARGET/bin/program\"}"
