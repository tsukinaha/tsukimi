#!/usr/bin/env bash
# Build Tsukimi Android APK for a given architecture (aarch64 or x86_64).
#
# Usage: ./build-android.sh <aarch64|x86_64>
set -euo pipefail

ARCH="${1:?usage: build-android.sh <aarch64|x86_64>}"
cd "$(dirname "$0")"

case "$ARCH" in
    aarch64)
        ABI="arm64-v8a"
        TRIPLE="aarch64-linux-android"
        CLANG_PREFIX="aarch64-linux-android31"
        TRIPLE_ENV="AARCH64_LINUX_ANDROID"
        ;;
    x86_64)
        ABI="x86_64"
        TRIPLE="x86_64-linux-android"
        CLANG_PREFIX="x86_64-linux-android31"
        TRIPLE_ENV="X86_64_LINUX_ANDROID"
        ;;
    *)
        echo "build-android: unsupported arch '$ARCH' (expected aarch64 or x86_64)" >&2
        exit 1
        ;;
esac

PIXIEWOOD_DIR="${PIXIEWOOD_DIR:?PIXIEWOOD_DIR must point to a gtk-android-builder checkout}"
ANDROID_HOME="${ANDROID_HOME:?ANDROID_HOME must be set}"
NDK_VER=$(grep -oP '^android-ndk\s*=\s*"\K[^"]+' pixiewood.lock)
BUILD_TOOLS_VER=$(grep -oP '^android-build-tools\s*=\s*"\K[^"]+' pixiewood.lock)
ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/$NDK_VER}"
ANDROID_STUDIO_DIR="${ANDROID_STUDIO_DIR:-/opt/android-studio}"
MESON_BIN="${MESON_BIN:-meson}"
TSUKIMI_ANDROID_SYSROOT="${TSUKIMI_ANDROID_SYSROOT:-$PWD/.sysroot-$ARCH}"
export ANDROID_HOME ANDROID_NDK_HOME ANDROID_STUDIO_DIR TSUKIMI_ANDROID_SYSROOT

run_step() {
    local label="$1"
    shift
    local log_file="${TSUKIMI_ANDROID_SYSROOT}/${label}.log"
    mkdir -p "$(dirname "$log_file")"
    echo "=== [android:$ARCH] $label ==="
    if ! "$@" 2>&1 | tee "$log_file"; then
        (
            set +e +o pipefail
            err_lines=$(grep -iE 'ERROR:|FAILED:|error\[|fatal:|Problem encountered|Cannot find|Dependency .* not found|Configuration failed|missing|undefined reference' "$log_file" | tail -n 15 | tr '\r\n' '  ')
            tail_msg=$(tail -n 25 "$log_file" | tr '\r\n' '  ' | tail -c 1400)
            echo "::error title=android-$ARCH:$label::ERRORS: ${err_lines:0:1000} || TAIL: $tail_msg"
            if [ "$label" = "pixiewood-prepare" ] && [ -f ".pixiewood/bin-$ARCH/meson-logs/meson-log.txt" ]; then
                mtail=$(awk '/Traceback/{found=1} found{print}' ".pixiewood/bin-$ARCH/meson-logs/meson-log.txt" | tail -n 35 | tr '\r\n' '  ' | tail -c 1500)
                if [ -z "$mtail" ]; then
                    mtail=$(tail -n 25 ".pixiewood/bin-$ARCH/meson-logs/meson-log.txt" | tr '\r\n' '  ' | tail -c 1500)
                fi
                echo "::error title=android-$ARCH:meson-log::$mtail"
            fi
        )
        return 1
    fi
}

TC="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
[ -x "$TC/${CLANG_PREFIX}-clang" ] || {
    echo "build-android: NDK compiler missing: $TC/${CLANG_PREFIX}-clang" >&2
    exit 1
}

export "CC_${TRIPLE//-/_}=$TC/${CLANG_PREFIX}-clang"
export "CXX_${TRIPLE//-/_}=$TC/${CLANG_PREFIX}-clang++"
export "AR_${TRIPLE//-/_}=$TC/llvm-ar"
export "CARGO_TARGET_${TRIPLE_ENV}_LINKER=$TC/${CLANG_PREFIX}-clang"

# Patch Pixiewood's cross file to wrap NDK clang with ccache if installed.
python3 ./scripts/patch_meson_cross.py "$PIXIEWOOD_DIR/prepare/android.cross"

# Stage icon and per-arch Pixiewood manifest.
cp ../crates/tsukimi/resources/icons/moe.tsuna.tsukimi.svg icon.svg
sed "s/@ARCH@/$ARCH/g" pixiewood.xml.in > "pixiewood-$ARCH.xml"

# Fetch prebuilt libmpv for the target ABI.
python3 ./scripts/fetch-libmpv.py \
    --lock pixiewood.lock \
    --abi "$ABI" \
    --sysroot "$TSUKIMI_ANDROID_SYSROOT"

# Reuse cached Meson build tree (prebuilt .so/.a subprojects) when available.
if [ ! -f ".pixiewood/bin-$ARCH/build.ninja" ] || [ ! -f ".pixiewood/pixiewood.ini" ] || [ "${2:-}" = "--reprepare" ]; then
    rm -rf ".pixiewood/bin-$ARCH"
    run_step "pixiewood-prepare" \
        env -u PKG_CONFIG_PATH -u PKG_CONFIG_LIBDIR -u PKG_CONFIG_SYSROOT_DIR \
        perl "$PIXIEWOOD_DIR/pixiewood" prepare --release \
        --meson "$MESON_BIN" \
        -s "$ANDROID_HOME" \
        -t "$ANDROID_NDK_HOME" \
        -a "$ANDROID_STUDIO_DIR" \
        "pixiewood-$ARCH.xml"
else
    echo "=== [android:$ARCH] reusing cached .pixiewood/bin-$ARCH build tree ==="
fi

# Generate Gradle project + AndroidManifest.xml and apply manifest patch.
run_step "pixiewood-generate" perl "$PIXIEWOOD_DIR/pixiewood" generate
run_step "patch-manifest" python3 ./scripts/patch-manifest.py .pixiewood/android/app/src/main/AndroidManifest.xml

# Stage uninstalled .pc files for Cargo's -sys crates.
run_step "stage-pkgconfig" ./scripts/stage-pkgconfig.sh "$ARCH" "$ABI" ".pixiewood/bin-$ARCH" "$TSUKIMI_ANDROID_SYSROOT"

# Build native libraries + Rust staticlib + APK.
run_step "pixiewood-build" perl "$PIXIEWOOD_DIR/pixiewood" build

# Sign release APK (use release keystore secrets when provided, else debug keystore).
UNSIGNED=".pixiewood/android/app/build/outputs/apk/release/app-${ABI}-release-unsigned.apk"
SIGNED=".pixiewood/android/app/build/outputs/apk/release/app-${ABI}-release.apk"
[ -f "$UNSIGNED" ] || {
    echo "build-android: expected unsigned APK missing: $UNSIGNED" >&2
    ls -la .pixiewood/android/app/build/outputs/apk/release/ >&2 || true
    exit 1
}

KEYSTORE="${ANDROID_KEYSTORE_PATH:-$HOME/.android/debug.keystore}"
KS_PASS="${ANDROID_KEYSTORE_PASSWORD:-android}"
KS_ALIAS="${ANDROID_KEY_ALIAS:-androiddebugkey}"
KS_KEY_PASS="${ANDROID_KEY_PASSWORD:-$KS_PASS}"

if [ ! -f "$KEYSTORE" ]; then
    mkdir -p "$(dirname "$KEYSTORE")"
    keytool -genkeypair -keystore "$KEYSTORE" -alias "$KS_ALIAS" \
        -storepass "$KS_PASS" -keypass "$KS_KEY_PASS" \
        -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Tsukimi Android Debug,O=Tsukimi,C=US"
fi

APKSIGNER="$ANDROID_HOME/build-tools/$BUILD_TOOLS_VER/apksigner"
"$APKSIGNER" sign \
    --ks "$KEYSTORE" \
    --ks-pass "pass:$KS_PASS" \
    --key-pass "pass:$KS_KEY_PASS" \
    --ks-key-alias "$KS_ALIAS" \
    --out "$SIGNED" \
    "$UNSIGNED"
"$APKSIGNER" verify "$SIGNED"

echo "build-android: OK -> $SIGNED ($(du -h "$SIGNED" | cut -f1))"
