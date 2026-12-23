#!/bin/sh
# Builds the Arch Linux / Manjaro package from a release .deb in a container,
# then installs it there to check that it works. Needs Docker.
# Usage: desktop/packaging/arch/build.sh path/to/Couchline_X.Y.Z_amd64.deb outdir
set -eu
deb=$1 out=$2
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
version=$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$root/desktop/src-tauri/tauri.conf.json")
[ -n "$version" ] || { echo "no version in tauri.conf.json" >&2; exit 1; }

mkdir -p "$out"
work=$(mktemp -d)
trap '/bin/rm -rf "$work"' EXIT
cp "$here/PKGBUILD" "$root/LICENSE" "$work/"
cp "$deb" "$work/couchline.deb"

docker run --rm --platform linux/amd64 -e COUCHLINE_VERSION="$version" \
    -v "$work:/in:ro" -v "$(cd "$out" && pwd):/out" \
    archlinux:base-devel bash -euc '
        # The download sandbox needs syscalls that containers and x86 emulation
        # may not allow. This container is thrown away, so do without it.
        pacman() { command pacman --disable-sandbox "$@"; }
        pacman -Syu --noconfirm --needed >/dev/null
        useradd -m build
        install -d -o build /work && cp /in/* /work/ && chown build /work/*
        # Dependencies are checked by the pacman -U below.
        cd /work && runuser -u build -- makepkg --nodeps
        pkg=$(ls couchline-*-x86_64.pkg.tar.zst)
        pacman -U --noconfirm "$pkg" >/dev/null
        test -x /usr/bin/couchline && test -e /usr/share/couchline/pacman
        ls /usr/share/applications/*ouchline*.desktop
        missing=$(ldd /usr/bin/couchline | grep "not found" || true)
        [ -z "$missing" ] || { echo "$missing" >&2; exit 1; }
        install -m 0644 "$pkg" /out/
    '
ls -lh "$out"
