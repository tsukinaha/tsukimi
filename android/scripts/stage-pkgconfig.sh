#!/usr/bin/env bash
# Stage Cargo's pkg-config files and proxy-libintl paths for the Android target.
set -euo pipefail

ARCH="${1:?usage: stage-pkgconfig.sh <arch> <abi> <build-dir> <sysroot>}"
ABI="${2:?usage: stage-pkgconfig.sh <arch> <abi> <build-dir> <sysroot>}"
BUILD_DIR="${3:?usage: stage-pkgconfig.sh <arch> <abi> <build-dir> <sysroot>}"
SYSROOT="${4:?usage: stage-pkgconfig.sh <arch> <abi> <build-dir> <sysroot>}"

PC_SRC="$BUILD_DIR/meson-uninstalled"
PC_DST="$SYSROOT/lib/$ABI/pkgconfig"

[ -d "$PC_SRC" ] || {
    echo "stage-pkgconfig: missing $PC_SRC" >&2
    exit 1
}

mkdir -p "$PC_DST"
for pc in "$PC_SRC"/*-uninstalled.pc; do
    [ -f "$pc" ] || continue
    base=$(basename "$pc" -uninstalled.pc)
    cp "$pc" "$PC_DST/$base.pc"
done

# If gst-full only emitted gstreamer-full-1.0.pc, alias it for gstreamer-sys.
if [ ! -f "$PC_DST/gstreamer-1.0.pc" ] && [ -f "$PC_DST/gstreamer-full-1.0.pc" ]; then
    cp "$PC_DST/gstreamer-full-1.0.pc" "$PC_DST/gstreamer-1.0.pc"
fi

for required in gtk4 libadwaita-1 glib-2.0 gstreamer-1.0; do
    [ -f "$PC_DST/$required.pc" ] || {
        echo "stage-pkgconfig: required $required.pc missing in $PC_DST" >&2
        ls -la "$PC_DST" >&2 || true
        exit 1
    }
done

# Prepare a GETTEXT_DIR layout so gettext-sys skips building GNU gettext from source.
mkdir -p "$SYSROOT/gettext/lib" "$SYSROOT/gettext/include" "$SYSROOT/gettext/bin"
if [ -f "$BUILD_DIR/subprojects/proxy-libintl/libintl.h" ]; then
    cp "$BUILD_DIR/subprojects/proxy-libintl/libintl.h" "$SYSROOT/gettext/include/"
fi

echo "stage-pkgconfig: staged $(ls -1 "$PC_DST"/*.pc | wc -l) .pc files for $ARCH ($ABI) into $PC_DST"
