#!/bin/sh
# Builds the wpa_supplicant a recovery carries for a phone whose own does not
# run inside it (devices/r8q.toml: the S20 FE's registers with
# hwservicemanager, which a recovery has not): wpa_supplicant 2.11 with
# OpenSSL 3.0 and libnl-tiny, linked statically for arm64 Android 30, so that
# it asks for no library and holds no partition. Give the result to
# `skyward-pack recovery --supplicant`.
#
#   ANDROID_NDK_HOME=... sh scripts/wpa_supplicant/build.sh <work folder>
#
# Licences: wpa_supplicant BSD-3-Clause, OpenSSL Apache-2.0, libnl-tiny
# LGPL-2.1; their sources are fetched below, checked against these sums.
# The paths of the machine that built it are written as neutral ones, and
# the build fails where one is left in the program.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=${1:?a work folder}
ndk=${ANDROID_NDK_HOME:?the NDK}
bin=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
mkdir -p "$work/src" "$work/out/lib"
work=$(cd "$work" && pwd)
# The general before the particular: the compilers take the last that
# matches.
map="-ffile-prefix-map=$HOME=/build -ffile-prefix-map=$ndk=/ndk -ffile-prefix-map=$work=/src"
cd "$work/src"
fetch() { [ -f "$2" ] || curl -sSfL -o "$2" "$1"; echo "$3  $2" | sha256sum -c -; }
fetch https://w1.fi/releases/wpa_supplicant-2.11.tar.gz wpa_supplicant-2.11.tar.gz 912ea06f74e30a8e36fbb68064d6cdff218d8d591db0fc5d75dee6c81ac7fc0a
fetch https://github.com/openssl/openssl/releases/download/openssl-3.0.15/openssl-3.0.15.tar.gz openssl-3.0.15.tar.gz 23c666d0edf20f14249b3d8f0368acaee9ab585b09e1de82107c66e1f3ec9533
[ -d libnl-tiny ] || git clone -q https://git.openwrt.org/project/libnl-tiny.git
git -C libnl-tiny checkout -q 40493a6

# OpenSSL, static.
cd "$work" && rm -rf openssl-3.0.15 stage && tar xzf src/openssl-3.0.15.tar.gz && cd openssl-3.0.15
# Its prefix is compiled in, as the folder it loads modules from: a neutral
# one, installed into a staging root.
# shellcheck disable=SC2086 # $map is split into flags.
PATH=$bin:$PATH ANDROID_NDK_ROOT=$ndk ./Configure android-arm64 -D__ANDROID_API__=30 no-shared no-tests no-engine no-dso no-ui-console \
    --prefix=/skyward/ssl --libdir=lib --openssldir=/skyward/ssl $map > ../openssl.log
PATH=$bin:$PATH make -j"$(nproc)" build_libs >> ../openssl.log && make install_dev DESTDIR="$work/stage" >> ../openssl.log
cp -r "$work/stage/skyward/ssl/include" "$work/stage/skyward/ssl/lib" "$work/out/"

# libnl-tiny, static. Bionic carries the kernel's netlink definitions, which
# libnl-tiny's own copy would define a second time.
cd "$work" && rm -rf libnl-src libnl-build && cp -r src/libnl-tiny libnl-src
h=libnl-src/include/netlink/netlink-kernel.h
{ printf '#ifdef __ANDROID__\n#include <linux/netlink.h>\n#else\n'; cat "$h"; printf '#endif\n'; } > "$h.new" && mv "$h.new" "$h"
cmake -S libnl-src -B libnl-build -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" -DANDROID_ABI=arm64-v8a \
    -DANDROID_PLATFORM=30 -DCMAKE_BUILD_TYPE=Release -DCMAKE_C_FLAGS="$map" > libnl.log
cmake --build libnl-build --target nl-tiny-static -j"$(nproc)" >> libnl.log
rm -rf out/include/libnl-tiny && mkdir -p out/include/libnl-tiny && cp -r libnl-src/include/. out/include/libnl-tiny/
cp libnl-build/libnl-tiny.a out/lib/
# Bionic has no librt or libpthread apart from libc; the Makefile links both.
for l in rt pthread; do "$bin/llvm-ar" rcs "out/lib/lib$l.a"; done

# wpa_supplicant.
rm -rf wpa_supplicant-2.11 && tar xzf src/wpa_supplicant-2.11.tar.gz && cd wpa_supplicant-2.11/wpa_supplicant
cp "$here/config" .config
CC=$bin/aarch64-linux-android30-clang \
EXTRA_CFLAGS="-Os $map -I$work/out/include -I$work/out/include/libnl-tiny -DCONFIG_LIBNL20 -D_GNU_SOURCE" \
LDFLAGS="-static -L$work/out/lib" make -j"$(nproc)" wpa_supplicant > "$work/wpa_supplicant.log"
"$bin/llvm-strip" wpa_supplicant
cp wpa_supplicant "$work/wpa_supplicant"
for path in "$HOME" "$ndk" "$work"; do
    if grep -a -q -F "$path" "$work/wpa_supplicant"; then
        echo "wpa_supplicant still carries $path" >&2
        exit 1
    fi
done
sha256sum "$work/wpa_supplicant"
