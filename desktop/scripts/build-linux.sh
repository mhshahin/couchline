#!/bin/sh
# Builds the Linux x86_64 AppImage in an Ubuntu 22.04 container, so it can be
# made from macOS or any other Linux. Output: desktop/dist-linux/.
# Usage: desktop/scripts/build-linux.sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$here/dist-linux"
docker build --platform linux/amd64 -t couchline-linux-build "$here/scripts/linux"
docker run --rm --platform linux/amd64 --dns 1.1.1.1 --dns 8.8.8.8 \
    -v "$here:/src:ro" \
    -v "$here/dist-linux:/out" \
    -v couchline-cargo:/root/.cargo/registry \
    -v couchline-target:/work/src-tauri/target \
    couchline-linux-build bash -euc '
        rsync -a --exclude node_modules --exclude dist --exclude dist-linux --exclude src-tauri/target /src/ /work/
        cd /work && npm ci --no-audit --no-fund
        # Local test build: no updater signature (the release workflow signs).
        build() { npx tauri build --bundles appimage --config "{\"bundle\":{\"createUpdaterArtifacts\":false}}"; }
        # Under x86 emulation (Docker on Apple silicon) the AppImage magic bytes
        # in the ELF padding make the linuxdeploy tools fail with "Exec format
        # error". Tauri downloads its AppImage plugin again on every build, so
        # zero the bytes after it has set up the AppDir and run linuxdeploy
        # the way Tauri does.
        package() {
            cd src-tauri/target/release/bundle/appimage
            for f in tools/*.AppImage; do
                printf "\0\0\0" | dd of="$f" bs=1 seek=8 count=3 conv=notrunc status=none
            done
            version=$(node -p "require(\"/work/src-tauri/tauri.conf.json\").version")
            PATH="$PWD/tools:$PATH" ARCH=x86_64 OUTPUT="Couchline_${version}_amd64.AppImage" \
                tools/linuxdeploy-*-x86_64.AppImage --appimage-extract-and-run \
                --appdir Couchline.AppDir --plugin gtk --output appimage
            cd /work
        }
        build || package
        cp src-tauri/target/release/bundle/appimage/*.AppImage /out/
    '
ls -lh "$here/dist-linux"
