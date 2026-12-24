# A shim hands on a variable whose name is no shell identifier, as cargo's
# CARGO_BIN_EXE_my-tool is to rustc.
set -eu
tree=$PWD
relmap tools shims --out "$tree/shims" --root "$tree" --root "$tree/a" > shims.out
mkdir -p "$tree/other"
printf '#!/bin/bash\nprintenv CARGO_BIN_EXE_my-tool || echo dropped\n' > "$tree/other/hosty"
chmod +x "$tree/other/hosty"
PATH="$tree/shims:$PATH:$tree/other"
export PATH
echo "through the shim: $(cd "$HOME" && env CARGO_BIN_EXE_my-tool=kept hosty)"
