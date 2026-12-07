# Builds dist/ft_2.0.0_all.deb: ft under usr/share/ft/bin, beside a
# file outside the unpacked directory.
set -eu
root=$(mktemp -d)
mkdir -p "$root/DEBIAN" "$root/usr/share/ft/bin" "$root/usr/share/doc/ft" dist
printf 'Package: ft\nVersion: 2.0.0\nArchitecture: all\nMaintainer: demo <demo@example.com>\nDescription: demo\n' >"$root/DEBIAN/control"
printf '#!/bin/sh\necho "ft 2.0.0"\n' >"$root/usr/share/ft/bin/ft"
chmod 0755 "$root/usr/share/ft/bin/ft"
echo readme >"$root/usr/share/doc/ft/README"
dpkg-deb --root-owner-group -Zgzip --build "$root" dist/ft_2.0.0_all.deb >/dev/null
rm -rf "$root"
