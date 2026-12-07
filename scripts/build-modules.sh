#!/bin/sh
# The programs the modules the recovery carries run, built for the phone:
# `download`, a whole file that needs nothing of the phone's own libraries
# once it is in a module's folder, since a module's world holds no linker and
# no libc. A picture is opened by the file manager itself, so there is no
# `view` module any more.
#
# The NDK here carries only the Windows toolchain, whose clang cannot be run
# in this system: this host's clang crosses against that NDK's sysroot, as
# `scripts/clippy-android.sh` does for the recovery itself. Set
# ANDROID_NDK_HOME to the NDK; nothing is guessed.

set -eu

TARGET=aarch64-linux-android
PLATFORM=30
OUT=${OUT:-target/$TARGET/release}

say() {
	echo "build-modules: $*" >&2
}

NDK=${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK}
PREBUILT=$(ls -d "$NDK"/toolchains/llvm/prebuilt/* 2>/dev/null | head -1) || true
[ -n "${PREBUILT:-}" ] || { say "no toolchain under $NDK"; exit 1; }
CLANG_LIBS=$(ls -d "$PREBUILT"/lib/clang/*/lib/linux/aarch64 2>/dev/null | head -1) || true

# cc-rs asks for a compiler named for the target, and takes the NDK's own
# when it is told where the NDK is: it is not told, and is given this.
LINKER=${TMPDIR:-/tmp}/skyward-android-link
cat > "$LINKER" <<EOF
#!/bin/sh
exec clang --target=$TARGET$PLATFORM --sysroot=$PREBUILT/sysroot -L$CLANG_LIBS "\$@"
EOF
chmod +x "$LINKER"

# A whole file, with no dynamic section to look for a linker with.
unset ANDROID_NDK_HOME
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$LINKER \
	CC_aarch64_linux_android=$LINKER \
	AR_aarch64_linux_android=$(command -v ar) \
	RUSTFLAGS='-C target-feature=+crt-static' \
	cargo build -p skyward-tools --release --target "$TARGET" "$@"

for name in download; do
	at="$OUT/$name"
	[ -x "$at" ] || { say "$at was not built"; exit 1; }
	if readelf -d "$at" 2>/dev/null | grep -q '(NEEDED)'; then
		say "$at needs libraries of the phone's"; exit 1
	fi
	say "$at, $(wc -c < "$at") bytes"
done
