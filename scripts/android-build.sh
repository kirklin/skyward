#!/bin/sh
# Run a cargo command for the phone with this host's clang against the NDK's
# sysroot: the NDK unpacked here only carries the Windows toolchain, whose
# clang WSL cannot run, and cargo ndk insists on that one.
set -eu

NDK=${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK}
TARGET=aarch64-linux-android
PLATFORM=30

PREBUILT=$(ls -d "$NDK"/toolchains/llvm/prebuilt/* 2>/dev/null | head -1) || true
[ -n "${PREBUILT:-}" ] || { echo "no toolchain under $NDK" >&2; exit 1; }
CLANG_LIBS=$(ls -d "$PREBUILT"/lib/clang/*/lib/linux/aarch64 2>/dev/null | head -1) || true

LINKER=${TMPDIR:-/tmp}/skyward-android-link
cat > "$LINKER" <<EOF
#!/bin/sh
exec clang --target=$TARGET$PLATFORM --sysroot=$PREBUILT/sysroot -L$CLANG_LIBS "\$@"
EOF
chmod +x "$LINKER"

# cc-rs takes the NDK's own compiler when it is told where the NDK is: it is
# not told here, and is given this one instead.
unset ANDROID_NDK_HOME
exec env \
	CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$LINKER \
	CC_aarch64_linux_android=$LINKER \
	AR_aarch64_linux_android=$(command -v ar) \
	"$@"
