#!/bin/sh
# Build the Skyward recovery image for the OnePlus Ace 6 (PLQ110 / OP6113L1)
# in one go: take the stock recovery out of a full update package (a local
# zip or an HTTPS URL), check the fonts that travel in the image, build the
# two Android programs and the packer, and pack the image.
#
#   OTA=/path/to/PL110_17.0.1.200.zip ./scripts/build-plq110.sh
#   OTA=https://example/PL110_17.0.1.200.zip ./scripts/build-plq110.sh
#   STOCK=/path/to/recovery.img ./scripts/build-plq110.sh     # already out
#   ANDROID_NDK_HOME=/path/to/android-ndk-r29 ...             # where the NDK is
#   CHECK_ONLY=1 ... ./scripts/build-plq110.sh                # inputs only
#   SEVEN_ZIP=/path/to/7zz ./scripts/build-plq110.sh          # carry real 7-Zip
#   SEVEN_ZIP_LICENSES=/path/with/the/3/texts ./scripts/build-plq110.sh
#   STOCK_AVB=1 STOCK=/path/to/stock-recovery.img ./scripts/build-plq110.sh
#       also write ${OUT%.img}-stock-avb.img with the stock signed AVB tail
#       transplanted for a bootloader that checks (or is locked to) it.
#   BASELINE=/path/to/another-recovery.img ./scripts/build-plq110.sh
#       build on another recovery image instead of the stock one, its
#       ramdisk the base: CONFIG= names the device configuration to write
#       (default devices/PLQ110.toml), KEEP=a,b leaves those ramdisk
#       files as the base has them, BINARY=/SYSTEM_INIT= carry given
#       programs instead of the ones built here, and WITHOUT=a,b removes
#       components the base image still holds.
#   SKYWARD_BUILD_TAG=theme-home-0.6.2-r29-online-update ./scripts/build-plq110.sh
#       name the release this image is for; it lets the online updater
#       order builds of one version. A tree checked out at a release tag
#       uses that tag when this is not given. SKYWARD_BUILD_NUMBER names
#       the `rNN` build number directly; it is read from the tag otherwise.
#
# Needs Rust 1.100.0 and the Android NDK r29 (its own clang is the linker),
# and runs from anywhere inside the checkout.
API=${API:-30}
set -eu

# The recovery the image is built on: the one in PL110_17.0.1.200(CN01),
# whose SHA-256 the packer checks the package's own recovery against.
STOCK_SHA=315f4aac8c30c9989ad59ec1021aba0cb338235f00eb9522c8c9f70560e01887
# The two typefaces that go into the ramdisk, as this tree carries them.
MISANS_SHA=0ddef90648998900175cfdca9a6f087a2544c182f130b0ad4f7e94a03a115e79
KIRKMONO_SHA=91f87957434d381a03f52c5d8348f22ba676ca6232730b5a106387ba75b18264
NOTO_SHA=469e3b92d63cfc203789f8742f1835b8672c7b5995ab4a832f1699b712a5afcc
NOTO_FLAGS_SHA=509d49e189802591da8db061038409c91811916198ba6b4ba7ef360ccb166f99
NOTO_OFL_SHA=0dab92d0544f7b233403f14b84a663bdbfa746982eda629e7f4f9ffe1b036feb

REPO=$(cd "$(dirname "$0")/.." && pwd)
cd "$REPO"
# The release tag this build answers to, for ordering same-version builds
# online. A build from a tagged tree carries its tag; SKYWARD_BUILD_TAG can
# name it when the image is built before the tag is made.
if [ -z "${SKYWARD_BUILD_TAG:-}" ] && command -v git >/dev/null 2>&1; then
    tag=$(git -C "$REPO" describe --tags --exact-match 2>/dev/null || true)
    [ -z "$tag" ] || SKYWARD_BUILD_TAG=$tag
fi
[ -z "${SKYWARD_BUILD_TAG:-}" ] || export SKYWARD_BUILD_TAG
if [ -z "${SKYWARD_BUILD_NUMBER:-}" ] && [ -n "${SKYWARD_BUILD_TAG:-}" ]; then
    SKYWARD_BUILD_NUMBER=$(python3 -c 'import re, sys; match = re.search(r"(?:^|-)r([1-9][0-9]*)(?:-|$)", sys.argv[1]); print(match.group(1) if match else "")' "$SKYWARD_BUILD_TAG")
fi
[ -z "${SKYWARD_BUILD_NUMBER:-}" ] || export SKYWARD_BUILD_NUMBER
BUILD=${BUILD:-$REPO/.build}
STOCK=${STOCK:-$BUILD/stock-recovery-plq110.img}
BASELINE=${BASELINE:-}
CONFIG=${CONFIG:-$REPO/devices/PLQ110.toml}
KEEP=${KEEP:-}
# Components a build stopped carrying: files the base image may still hold.
WITHOUT=${WITHOUT:-skyward/libskyward_wpe_download.so,skyward/libskyward_wpe_hook.so,usr/lib/bluetooth/obexd,usr/bin/obexctl,system/bin/obexctl,usr/bin/skyward-obex,lib/ld-musl-aarch64.so.1,lib/libc.musl-aarch64.so.1}
WITHOUT_TREE=${WITHOUT_TREE:-skyward/bluez/musl}
BINARY=${BINARY:-}
SYSTEM_INIT=${SYSTEM_INIT:-}
OUT=${OUT:-$REPO/skyward-plq110-0.6.2-ossi.img}

say() { printf '%s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

hash_of() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
    else shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

check_fonts() {
    for font in MiSansVF.ttf KirkMono-Regular.ttf KirkMono-OFL.txt; do
        [ -f "resources/fonts/$font" ] || die "resources/fonts/$font is missing"
    done
    actual=$(hash_of resources/fonts/MiSansVF.ttf)
    [ "$actual" = "$MISANS_SHA" ] || die "resources/fonts/MiSansVF.ttf is $actual, not $MISANS_SHA"
    actual=$(hash_of resources/fonts/KirkMono-Regular.ttf)
    [ "$actual" = "$KIRKMONO_SHA" ] || die "resources/fonts/KirkMono-Regular.ttf is $actual, not $KIRKMONO_SHA"
    for pair in "NotoColorEmoji.ttf:$NOTO_SHA" "NotoColorEmojiFlags.ttf:$NOTO_FLAGS_SHA" "NotoColorEmoji-OFL.txt:$NOTO_OFL_SHA"; do
        name=${pair%%:*}
        want=${pair#*:}
        [ -f "resources/fonts/$name" ] || die "resources/fonts/$name is missing"
        actual=$(hash_of "resources/fonts/$name")
        [ "$actual" = "$want" ] || die "resources/fonts/$name is $actual, not $want"
    done
    say "fonts: MiSansVF.ttf, KirkMono-Regular.ttf and the Noto emoji faces check out"
}

resolve_stock() {
    if [ -n "$BASELINE" ]; then
        [ -f "$BASELINE" ] || die "BASELINE=$BASELINE is not a file"
        say "baseline recovery: $BASELINE"
        return
    fi
    if [ -f "$STOCK" ]; then
        actual=$(hash_of "$STOCK")
        [ "$actual" = "$STOCK_SHA" ] || die "$STOCK is $actual, not the $STOCK_SHA this port is built on"
        say "stock recovery: $STOCK"
        return
    fi
    [ -n "${OTA:-}" ] || die "no stock recovery at $STOCK and no OTA=... given.
Download the full package PL110_17.0.1.200(CN01) and run again with
  OTA=/path/to/PL110_17.0.1.200.zip $0
or point STOCK= at a recovery.img that hashes to $STOCK_SHA."
    mkdir -p "$BUILD"
    say "taking the recovery partition out of $OTA"
    python3 scripts/ota-recovery.py --ota "$OTA" --out "$STOCK" --expect-sha256 "$STOCK_SHA"
    actual=$(hash_of "$STOCK")
    [ "$actual" = "$STOCK_SHA" ] || die "$STOCK is $actual, not $STOCK_SHA"
}

check_tools() {
    command -v cargo >/dev/null 2>&1 || die "cargo is not on PATH"
    version=$(rustc --version | cut -d' ' -f2)
    case "$version" in
        1.100.*) ;;
        *) say "warning: this tree is made for Rust 1.100.0, and $version is on PATH" ;;
    esac
    command -v cc >/dev/null 2>&1 || die "no host C compiler (cc) for the build scripts"
    NDK=${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}
    [ -n "$NDK" ] || die "set ANDROID_NDK_HOME to the Android NDK r29 folder"
    [ -f "$NDK/source.properties" ] || die "$NDK does not look like an NDK (no source.properties)"
    case "$(uname -m)" in
        aarch64|arm64) host=linux-arm64 ;;
        x86_64|amd64) host=linux-x86_64 ;;
        *) die "no NDK toolchain for a $(uname -m) host" ;;
    esac
    toolchain=$NDK/toolchains/llvm/prebuilt/$host/bin
    clang=$toolchain/aarch64-linux-android${API}-clang
    [ -x "$clang" ] || die "$clang is missing from $NDK"
    export CC_aarch64_linux_android=$clang
    export CXX_aarch64_linux_android=$clang++
    export AR_aarch64_linux_android=$toolchain/llvm-ar
    export RANLIB_aarch64_linux_android=$toolchain/llvm-ranlib
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$clang
    say "NDK: $NDK (API $API, host $host)"
}

check_fonts
resolve_stock

if [ "${CHECK_ONLY:-0}" = "1" ]; then
    say "check only: inputs are ready; the image would be $OUT"
    exit 0
fi

check_tools

if [ -n "$BINARY" ]; then
    say "carrying the recovery service at $BINARY"
else
    say "building the recovery service"
    cargo build --release -p skyward --target aarch64-linux-android
    BINARY=target/aarch64-linux-android/release/skyward
fi
if [ -n "$SYSTEM_INIT" ]; then
    say "carrying the second system's first program at $SYSTEM_INIT"
else
    say "building the second system's first program"
    RUSTFLAGS="-C target-feature=+crt-static" \
        cargo build --release -p skyward-system-init \
        --target aarch64-linux-android --target-dir target/system-init
    SYSTEM_INIT=target/system-init/aarch64-linux-android/release/system-init
fi

say "building the AERA audio service"
"$CC_aarch64_linux_android" -O2 -fPIE -pie -s -Wl,-z,max-page-size=4096 \
    -o target/aarch64-linux-android/release/aera-audio-service \
    resources/aera-audio/aera_audio_service.c -lbinder_ndk -ldl -llog

say "building the fingerprint helper's binder compatibility library"
"$CC_aarch64_linux_android" -O2 -fPIC -shared -s -Wl,-soname,libskyward-binder-compat.so \
    -Wl,--version-script=resources/fingerprint/binder_compat.map \
    -o target/aarch64-linux-android/release/libskyward-binder-compat.so \
    resources/fingerprint/binder_compat.c

say "building the packer"
cargo build --release -p skyward-pack

say "packing"
BASE=${BASELINE:-$STOCK}
set -- recovery \
    --stock "$BASE" \
    --binary "$BINARY" \
    --system-init "$SYSTEM_INIT" \
    --config "$CONFIG" \
    --font resources/fonts/MiSansVF.ttf \
    --mono resources/fonts/KirkMono-Regular.ttf \
    --mono-license resources/fonts/KirkMono-OFL.txt \
    --also resources/fonts/NotoColorEmoji.ttf:skyward/NotoColorEmoji.ttf:0644 \
    --also resources/fonts/NotoColorEmojiFlags.ttf:skyward/NotoColorEmojiFlags.ttf:0644 \
    --also resources/fonts/NotoColorEmoji-OFL.txt:skyward/NotoColorEmoji-OFL.txt:0644 \
    --also resources/cellular/libqcril_trace.so:system/lib64/libqcril_trace.so:0644 \
    --also resources/cellular/libpm_log.so:system/lib64/libpm_log.so:0644 \
    --also resources/cellular/libqcrild_binder_init.so:system/lib64/libqcrild_binder_init.so:0644 \
    --also resources/cellular/skyward-qmi:system/bin/skyward-qmi:0755 \
    --also resources/cellular/skyward-storage-ready:system/bin/skyward-storage-ready:0755 \
    --also resources/cellular/skyward-radio:system/bin/skyward-radio:0755 \
    --also target/aarch64-linux-android/release/aera-audio-service:system/bin/aera-audio-service:0755 \
    --also resources/aera-audio/aera-audio-bootstrap:system/bin/aera-audio-bootstrap:0755 \
    --also resources/aera-audio/aera-audio.rc:system/etc/init/aera-audio.rc:0644 \
    --also resources/aera-audio/bin/aera-pd-mapper:system/bin/aera-pd-mapper:0755 \
    --also resources/aera-audio/bin/aera-dspservice:system/bin/aera-dspservice:0755 \
    --also resources/aera-audio/bin/aera-audioadsprpcd:system/bin/aera-audioadsprpcd:0755 \
    --also resources/fingerprint/system/bin/logd:system/bin/logd:0755 \
    --also resources/fingerprint/system/bin/logd.bin:system/bin/logd.bin:0755 \
    --also resources/fingerprint/system/lib64/aera-logd/libbase.so:system/lib64/aera-logd/libbase.so:0644 \
    --also target/aarch64-linux-android/release/libskyward-binder-compat.so:system/lib64/libskyward-binder-compat.so:0644 \
    --also resources/fingerprint/system/bin/hwservicemanager:system/bin/hwservicemanager:0755 \
    --also resources/fingerprint/system/lib64/libapexsupport.so:system/lib64/libapexsupport.so:0644 \
    --also resources/fingerprint/system/bin/aera-fingerprint:system/bin/aera-fingerprint:0755 \
    --also resources/fingerprint/system/bin/hw/vendor.oplus.hardware.biometrics.fingerprint@2.1-service_uff:system/bin/hw/vendor.oplus.hardware.biometrics.fingerprint@2.1-service_uff:0755 \
    --also resources/fingerprint/system/bin/skyward-fingerprint-prepare:system/bin/skyward-fingerprint-prepare:0755 \
    --also resources/fingerprint/system/etc/init/skyward-fingerprint.rc:system/etc/init/skyward-fingerprint.rc:0644 \
    --also resources/fingerprint/system/etc/vintf/manifest/manifest_oplus_fingerprint_aidl_v3.xml:system/etc/vintf/manifest/manifest_oplus_fingerprint_aidl_v3.xml:0644 \
    --also resources/fingerprint/README.md:skyward/licenses/fingerprint/README.md:0644 \
    --also resources/aera-audio/README.md:skyward/licenses/aera-audio/README.md:0644 \
    --also resources/aera-media/README.md:skyward/licenses/aera-media/README.md:0644 \
    --also resources/aera-media/LICENSE:skyward/licenses/aera-media/LICENSE:0644 \
    --also resources/aera-media/NOTICE.md:skyward/licenses/aera-media/NOTICE.md:0644 \
    --also resources/aera-media/LICENSE.GPL-2:skyward/licenses/aera-media/LICENSE.GPL-2:0644 \
    --also resources/aera-media/LICENSE.LGPL-2:skyward/licenses/aera-media/LICENSE.LGPL-2:0644 \
    --also resources/aera-media/LICENSE.libjpeg-turbo.md:skyward/licenses/aera-media/LICENSE.libjpeg-turbo.md:0644 \
    --also resources/aera-media/README.ijg:skyward/licenses/aera-media/README.ijg:0644 \
    --out "$OUT"
# The vendor/keymint programs and their libraries, for a slot whose own
# super has no logical partitions. Extracted into /skyward/embedded at
# runtime; the fstab is the one the source recovery uses.
if [ -f resources/vendor-keymint/root.tar.xz ]; then
    set -- "$@" \
        --also resources/vendor-keymint/root.tar.xz:skyward/vendor-keymint.tar.xz:0644 \
        --also resources/vendor-keymint/fstab.qcom:vendor/etc/fstab.qcom:0644 \
        --also resources/vendor-keymint/README.md:skyward/licenses/vendor-keymint/README.md:0644
    say "also: embedded vendor/keymint"
fi
# The Debian BlueZ and D-Bus userland for the Bluetooth stack, with the
# libc it was built against, under /lib and /usr of the ramdisk.
if [ -d resources/bluez/root ]; then
    set -- "$@" --also-tree "resources/bluez/root:"
fi
if [ -d resources/bluez-alsa/root ]; then
    set -- "$@" --also-tree "resources/bluez-alsa/root:"
fi
# No program in this recovery is 32-bit; its 32-bit Android libraries are
# dead weight in the ramdisk.
set -- "$@" --without-tree system/lib
# A real 7-Zip some install scripts call, where the one to carry is given.
if [ -n "${SEVEN_ZIP:-}" ]; then
    [ -f "$SEVEN_ZIP" ] || die "SEVEN_ZIP=$SEVEN_ZIP is not a file"
    set -- "$@" --also "$SEVEN_ZIP:system/bin/7zz:0755" --also-link "system/bin/7z:7zz"
    say "also: the 7-Zip at $SEVEN_ZIP"
    if [ -n "${SEVEN_ZIP_LICENSES:-}" ]; then
        for name in License.txt copying.txt unRarLicense.txt; do
            [ -f "$SEVEN_ZIP_LICENSES/$name" ] || continue
            set -- "$@" --also "$SEVEN_ZIP_LICENSES/$name:skyward/licenses/7zip/$name:0644"
        done
    fi
fi
# Files the base image keeps as they are, set after everything else.
if [ -n "$WITHOUT" ]; then
    for path in $(printf '%s' "$WITHOUT" | tr ',' ' '); do
        set -- "$@" --without "$path"
    done
fi
if [ -n "$WITHOUT_TREE" ]; then
    for path in $(printf '%s' "$WITHOUT_TREE" | tr ',' ' '); do
        set -- "$@" --without-tree "$path"
    done
fi
if [ -n "$KEEP" ]; then
    for path in $(printf '%s' "$KEEP" | tr ',' ' '); do
        set -- "$@" --keep "$path"
    done
fi
target/release/skyward-pack "$@"

size=$(wc -c < "$OUT")
[ "$size" = "104857600" ] || die "$OUT is $size bytes, and the recovery partition holds 104857600"
say "wrote $OUT ($size bytes)"
hash_of "$OUT" | tee "$OUT.sha256"
if [ -n "${STOCK_AVB:-}" ]; then
    [ -f "$STOCK" ] || die "STOCK_AVB needs STOCK= pointing at the stock recovery image"
    actual=$(hash_of "$STOCK")
    [ "$actual" = "$STOCK_SHA" ] || die "$STOCK is $actual, not the $STOCK_SHA this port is built on"
    STOCK_AVB_OUT=${STOCK_AVB_OUT:-${OUT%.img}-stock-avb.img}
    python3 scripts/transplant-avb.py "$STOCK" "$OUT" "$STOCK_AVB_OUT"
    size=$(wc -c < "$STOCK_AVB_OUT")
    [ "$size" = "104857600" ] || die "$STOCK_AVB_OUT is $size bytes, and the recovery partition holds 104857600"
    say "wrote $STOCK_AVB_OUT ($size bytes), carrying the stock signed AVB tail"
    hash_of "$STOCK_AVB_OUT" | tee "$STOCK_AVB_OUT.sha256"
fi
