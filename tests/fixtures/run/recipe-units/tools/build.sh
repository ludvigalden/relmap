# A stand-in compiler: it "builds" app from the sources it reads, as
# rustc would, and writes the dep-info file cargo writes beside the
# binary, naming every source it read by its absolute path. The app it
# writes logs each version probe to APP_PROBES when that is set.
# Usage: build.sh REPO PREFIX WORK
set -eu
repo=$1 prefix=$2 work=$3
banner=$(cat "$repo/assets/banner.txt")
marker=$(sed -n 's/^pub const MARKER: &str = "\(.*\)";$/\1/p' "$repo/lib/src/lib.rs")
mkdir -p "$prefix/bin"
printf '#!/bin/sh\nif [ "${1:-}" = --version ]; then [ -z "${APP_PROBES:-}" ] || echo probe >> "$APP_PROBES"; echo "app 0.1.0"; exit 0; fi\nprintf "%%s\\n%%s\\n" "%s" "%s"\n' "$banner" "$marker" > "$prefix/bin/app"
chmod +x "$prefix/bin/app"
printf '%s/bin/app: %s/app/src/main.rs %s/lib/src/lib.rs \\\n %s/assets/banner.txt\n\n%s/app/src/main.rs:\n' \
    "$prefix" "$repo" "$repo" "$repo" "$repo" > "$work/app.d"
