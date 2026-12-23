#!/bin/sh
set -eu
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
NDK=${ANDROID_NDK_HOME:-/root/ndk/android-ndk-r29}
CC=${CC:-$NDK/toolchains/llvm/prebuilt/linux-arm64/bin/aarch64-linux-android30-clang}
"$CC" -shared -fPIC -O2 -fvisibility=hidden -Wall -Wextra -Werror \
  -Wl,-soname,libskyward_wpe_download.so \
  -Wl,-z,max-page-size=16384 -Wl,-z,relro,-z,now -Wl,--gc-sections \
  -Wl,--no-undefined \
  -o "$root/resources/wpe/libskyward_wpe_download.so" \
  "$root/resources/wpe/wpe_download.c" -ldl
chmod 0644 "$root/resources/wpe/libskyward_wpe_download.so"
