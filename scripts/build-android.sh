#!/bin/sh
# Copyright (c) 2026 The Skyward Authors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build the recovery's two programs for arm64 Android as a release carries
# them: skyward itself and system-init, linked statically. Every path of
# the machine that built them that a program would otherwise carry (in
# panic messages and debug sections: the home folder, Cargo's and rustup's
# folders, the checkout, the target folder) is written as a neutral one, and
# the build fails where one is left.
#
#   ANDROID_NDK_HOME=... sh scripts/build-android.sh <out folder> [<api level, 30>]
#
# SKYWARD_RUSTFLAGS adds flags of the phone's own, such as
# "-C target-cpu=cortex-a55"; SKYWARD_CARGO_ARGS adds cargo arguments, such
# as "--config profile.release.lto=\"fat\"". Needs cargo-ndk.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:?an out folder}
api=${2:-30}
: "${ANDROID_NDK_HOME:?the NDK}"
home=${HOME:?}
cargo_home=${CARGO_HOME:-$home/.cargo}
rustup_home=${RUSTUP_HOME:-$home/.rustup}
target=${CARGO_TARGET_DIR:-$root/target}
mkdir -p "$out"
out=$(cd "$out" && pwd)

# The general before the particular: where two prefixes match, rustc takes
# the one given last.
sep=$(printf '\037')
remap=""
for pair in "$home=/build" "$cargo_home=/cargo" "$rustup_home=/rustup" "$target=/target" "$root=/skyward"; do
    remap="$remap$sep--remap-path-prefix=$pair"
done
flags() {
    extra=""
    for f in ${SKYWARD_RUSTFLAGS:-} "$@"; do extra="$extra$sep$f"; done
    printf '%s' "${remap#"$sep"}$extra"
}

cd "$root"
# shellcheck disable=SC2086 # SKYWARD_CARGO_ARGS is split into arguments.
CARGO_ENCODED_RUSTFLAGS=$(flags) cargo ndk -t arm64-v8a --platform "$api" build --release --locked -p skyward \
    --target-dir "$target/android" ${SKYWARD_CARGO_ARGS:-}
CARGO_ENCODED_RUSTFLAGS=$(flags -C target-feature=+crt-static) cargo ndk -t arm64-v8a --platform "$api" build --release --locked \
    -p skyward-system-init --target-dir "$target/android-static"
cp "$target/android/aarch64-linux-android/release/skyward" "$out/skyward"
cp "$target/android-static/aarch64-linux-android/release/system-init" "$out/system-init"

left=0
for program in "$out/skyward" "$out/system-init"; do
    for path in "$home" "$cargo_home" "$rustup_home" "$target" "$root"; do
        if grep -a -q -F "$path" "$program"; then
            echo "$(basename "$program") still carries $path" >&2
            left=1
        fi
    done
done
[ "$left" = 0 ] || exit 1
cd "$out" && sha256sum skyward system-init
