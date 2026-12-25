#!/usr/bin/env bash
# Build and cache a patched libgtk-4-1.dll matching the installed MSYS2 GTK4 version.
set -euo pipefail
trap 'echo "::error title=gtk4-patch::Failed at line $LINENO: $BASH_COMMAND"' ERR

CACHE_DIR="${1:?usage: build-patched-gtk4.sh <cache-dir> <patch-file>...}"
shift
if [ "$#" -lt 1 ]; then
    echo "usage: build-patched-gtk4.sh <cache-dir> <patch-file>..." >&2
    exit 1
fi
PATCH_FILES=("$@")

GTK_VER="$(pkg-config --modversion gtk4)"
GTK_MINOR="${GTK_VER%.*}"
MSYS_PREFIX="/${MSYSTEM,,}"

mkdir -p "$CACHE_DIR"

if [ -f "$CACHE_DIR/libgtk-4-1.dll" ] && [ "$(cat "$CACHE_DIR/version.txt" 2>/dev/null || true)" = "$GTK_VER" ]; then
    echo "build-patched-gtk4: cache hit for GTK ${GTK_VER}"
    cp -vf "$CACHE_DIR/libgtk-4-1.dll" "${MSYS_PREFIX}/bin/libgtk-4-1.dll"
    exit 0
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

TARBALL="gtk-${GTK_VER}.tar.xz"
URL="https://download.gnome.org/sources/gtk/${GTK_MINOR}/${TARBALL}"
echo "build-patched-gtk4: downloading ${URL}"
curl -fsSL -o "${WORK_DIR}/${TARBALL}" "$URL"

echo "build-patched-gtk4: extracting ${TARBALL}"
tar -xJf "${WORK_DIR}/${TARBALL}" -C "$WORK_DIR"
SRC_DIR="${WORK_DIR}/gtk-${GTK_VER}"

# Preserve MSYS2's font rendering patch when available.
FONT_PATCH="${WORK_DIR}/001-fix-font-rendering.patch"
if curl -fsSL -o "$FONT_PATCH" \
    "https://raw.githubusercontent.com/msys2/MINGW-packages/master/mingw-w64-gtk4/001-fix-font-rendering.patch"; then
    echo "build-patched-gtk4: applying MSYS2 001-fix-font-rendering.patch"
    patch -d "$SRC_DIR" -Np1 < "$FONT_PATCH" || echo "build-patched-gtk4: skipping font patch (already applied or changed)"
fi

for PATCH_FILE in "${PATCH_FILES[@]}"; do
    echo "build-patched-gtk4: applying ${PATCH_FILE}"
    patch -d "$SRC_DIR" -Np1 < "$PATCH_FILE"
done

BUILD_DIR="${WORK_DIR}/build"
MSYS2_ARG_CONV_EXCL="--prefix=" meson setup "$BUILD_DIR" "$SRC_DIR" \
    --prefix="$MSYS_PREFIX" \
    --buildtype=release \
    --wrap-mode=nodownload \
    -Dbuild-demos=false \
    -Dbuild-examples=false \
    -Dbuild-tests=false \
    -Dbuild-testsuite=false \
    -Dintrospection=disabled \
    -Ddocumentation=false \
    -Dman-pages=false \
    -Dmacos-backend=false \
    -Dx11-backend=false \
    -Dwayland-backend=false \
    -Dbroadway-backend=false \
    -Dmedia-gstreamer=enabled \
    -Dvulkan=enabled \
    -Dcolord=disabled \
    -Dprint-cups=disabled \
    -Dcloudproviders=disabled \
    -Dtracker=disabled \
    -Dsysprof=disabled

echo "build-patched-gtk4: compiling libgtk-4-1.dll"
BUILD_LOG="${WORK_DIR}/ninja.log"
if ! ninja -k 20 -C "$BUILD_DIR" gtk/libgtk-4-1.dll >"$BUILD_LOG" 2>&1; then
    tail -n 160 "$BUILD_LOG"
    ERR_LINE="$(grep -E 'error:|FAILED:' "$BUILD_LOG" | head -n 12 | tr '\n' ' ' | sed 's/%/%25/g; s/\r/%0D/g')"
    echo "::error title=gtk4-compile::${ERR_LINE:-ninja failed}"
    exit 1
fi
tail -n 20 "$BUILD_LOG"

[ -f "${BUILD_DIR}/gtk/libgtk-4-1.dll" ] || {
    echo "build-patched-gtk4: expected ${BUILD_DIR}/gtk/libgtk-4-1.dll not found" >&2
    exit 1
}

cp -vf "${BUILD_DIR}/gtk/libgtk-4-1.dll" "$CACHE_DIR/libgtk-4-1.dll"
printf '%s\n' "$GTK_VER" > "$CACHE_DIR/version.txt"
cp -vf "$CACHE_DIR/libgtk-4-1.dll" "${MSYS_PREFIX}/bin/libgtk-4-1.dll"
echo "build-patched-gtk4: installed patched libgtk-4-1.dll for GTK ${GTK_VER}"
