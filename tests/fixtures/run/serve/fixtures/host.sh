#!/bin/sh
# Puts an executable NAME on the case's PATH that prints LINE, as a
# tool the host has: host.sh DIR NAME LINE.
printf '#!/bin/sh\necho "%s"\n' "$3" > "$1/$2"
chmod +x "$1/$2"
